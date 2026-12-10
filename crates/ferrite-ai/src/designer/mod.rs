//! The AI game designer: an agent loop that calls the Claude Messages API
//! (raw HTTPS + SSE streaming; there is no official Rust SDK) with the
//! tool registry, for the desktop app's "AI game designer" panel.
//!
//! ```no_run
//! use ferrite_ai::designer::{DesignerConfig, DesignerEvent, DesignerSession};
//! use ferrite_ai::Workspace;
//!
//! let ws = Workspace::new("my-game").unwrap().into_shared();
//! let mut session = DesignerSession::new(DesignerConfig::default(), ws).unwrap();
//! let cancel = session.cancel_handle(); // give this to the UI's Stop button
//! let outcome = session.send("Make a small Snake game for the 48K.", |ev| match ev {
//!     DesignerEvent::TextDelta(t) => print!("{t}"),
//!     DesignerEvent::ToolCallStart { name, .. } => println!("\n[{name}]"),
//!     _ => {}
//! });
//! ```
//!
//! Each `send` runs the loop: stream a response; run its tool calls
//! (parallel calls' results go back together in one user message); repeat
//! until the model ends its turn, a request/cost budget is used up, or the
//! user cancels. The conversation is saved as JSON in the project
//! (`.ferrite/conversation.json`) after every step and resumed by the next
//! session.
//!
//! [`cli::CliSession`] is the other "brain" for the same panel: it drives
//! the user's logged-in Claude Code or Codex CLI (their subscription, no
//! API key) with these tools served over a per-send MCP server, and turns
//! the CLI's JSONL stream into the same [`DesignerEvent`]s.

mod api;
mod chat;
pub use chat::ChatProtocol;
pub mod cli;
pub mod pricing;
pub mod prompt;
mod sse;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

pub use api::ToolInput;
use api::{CallError, Delta, Streamed};
pub use pricing::{Price, Usage};

use crate::tools::{ApprovalRequest, Content, Registry, ToolOutput};
use crate::workspace::SharedWorkspace;

/// The API version this client is written against.
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Steps one message may take: API requests here, tool calls with a CLI
/// backend (see [`cli::CliConfig::max_steps`]).
pub const DEFAULT_MAX_STEPS: u32 = 60;
/// Where the conversation is kept inside the project.
pub const CONVERSATION_FILE: &str = ".ferrite/conversation.json";

const BETA_FALLBACK: &str = "server-side-fallback-2026-07-01";
const BETA_COMPACTION: &str = "compact-2026-01-12";
const BETA_OAUTH: &str = "oauth-2025-04-20";
const BETA_BINDING: &str = "thinking-binding-controls-2026-08-01";

/// How to authenticate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credentials {
    /// An API key passed in by the app (`x-api-key`).
    ApiKey(String),
    /// An OAuth access token (`Authorization: Bearer` + the OAuth beta).
    OAuthToken(String),
    /// `ANTHROPIC_API_KEY` from the environment; else, if `ant` (the
    /// Anthropic CLI) is installed and logged in,
    /// `ant auth print-credentials --access-token`.
    Auto,
}

/// Session settings. Construct with `..Default::default()`.
#[derive(Clone, Debug)]
pub struct DesignerConfig {
    pub chat: Option<ChatProtocol>,
    pub model_images: bool,
    pub model: String,
    /// `output_config.effort`: low, medium, high, xhigh, max. Sent
    /// explicitly (the model's own default is medium).
    pub effort: String,
    /// Room for thinking plus the reply.
    pub max_tokens: u32,
    /// `thinking.display`: "summarized" shows a summary of the reasoning
    /// and the progress notes between tool calls.
    pub thinking_display: String,
    pub base_url: String,
    pub credentials: Credentials,
    /// Server-side refusal fallbacks (`fallbacks: "default"`).
    pub fallbacks: bool,
    /// Server-side compaction of long conversations.
    pub compaction: bool,
    /// `eager_input_streaming` on every tool (input streams as it is
    /// written; it is validated here). Turn off for proxies that reject
    /// the field.
    pub eager_input_streaming: bool,
    /// API requests one `send` may make (each tool round is one): the
    /// message's step limit. The last request is told to sum up, and tool
    /// calls it still makes are not run.
    pub max_requests_per_send: u32,
    /// Stop a `send` once its estimated cost reaches this (US dollars).
    pub max_cost_per_send_usd: Option<f64>,
    /// Retries of 429 / 5xx / 529 / network errors per request.
    pub max_retries: u32,
    /// First backoff delay (doubles each retry) when the API gives no
    /// retry-after.
    pub retry_base_delay: Duration,
    pub max_retry_delay: Duration,
    /// Give up on a stream that sends nothing for this long.
    pub read_timeout: Duration,
    /// Override the price table (per million tokens).
    pub price: Option<Price>,
    /// Save the conversation in the project after every step.
    pub persist: bool,
    /// Continue the saved conversation when the session starts.
    pub resume: bool,
    /// More `anthropic-beta` values.
    pub extra_betas: Vec<String>,
    /// Width of the screenshot thumbnails in ToolResult events.
    pub thumbnail_width: u32,
}

impl Default for DesignerConfig {
    fn default() -> Self {
        DesignerConfig {
            chat: None,
            model_images: false,
            model: DEFAULT_MODEL.into(),
            effort: "high".into(),
            max_tokens: 64_000,
            thinking_display: "summarized".into(),
            base_url: "https://api.anthropic.com".into(),
            credentials: Credentials::Auto,
            fallbacks: true,
            compaction: true,
            eager_input_streaming: true,
            max_requests_per_send: DEFAULT_MAX_STEPS,
            max_cost_per_send_usd: Some(5.0),
            max_retries: 6,
            retry_base_delay: Duration::from_secs(1),
            max_retry_delay: Duration::from_secs(60),
            read_timeout: Duration::from_secs(300),
            price: None,
            persist: true,
            resume: true,
            extra_betas: Vec::new(),
            thumbnail_width: 176,
        }
    }
}

/// A small PNG of an image a tool returned (for the chat panel).
#[derive(Clone, Debug, PartialEq)]
pub struct Thumbnail {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The full image the model received.
    pub full_png: Vec<u8>,
}

/// Why a `send` ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// The model finished its turn.
    EndTurn,
    Cancelled,
    /// The message's step limit was reached (`max_requests_per_send`, or a
    /// CLI backend's `max_steps`); say "continue" to go on.
    RequestBudget,
    /// `max_cost_per_send_usd` reached.
    CostBudget,
    /// The request was declined (see the Refusal event).
    Refusal,
    /// The reply was cut off at max_tokens (say "continue" to go on).
    MaxTokens,
    /// The conversation no longer fits the context window.
    ContextWindow,
    /// An API or network error (see the Error event).
    Error,
    Other(String),
}

/// What the UI is told while a `send` runs.
#[derive(Clone, Debug, PartialEq)]
pub enum DesignerEvent {
    /// An API request starts (1, 2, ... within this send).
    RequestStart { request: u32 },
    /// Reply text, as it streams.
    TextDelta(String),
    /// Summarised reasoning and progress notes, as they stream.
    ThinkingDelta(String),
    ToolCallStart { id: String, name: String },
    /// Tool input JSON fragments as they stream.
    ToolInputDelta { id: String, partial_json: String },
    /// The complete, validated input; the tool runs next.
    ToolCallReady { id: String, name: String, input: Value },
    /// A tool finished (or was refused: invalid input, denied, cancelled).
    ToolResult { id: String, name: String, is_error: bool, text: String, images: Vec<Thumbnail> },
    /// The approval policy refused a call.
    ApprovalDenied { id: String, name: String, request: ApprovalRequest, reason: String },
    /// After each response: its usage and cost, and the running totals.
    /// The context size is `request.prompt_tokens()`.
    Usage { request: Usage, request_cost_usd: f64, total: Usage, total_cost_usd: f64, model: String },
    /// Subscription backends (Claude Code, Codex): tokens and model turns
    /// so far in this conversation, no price. `api_equivalent_usd` is what
    /// Claude Code estimates the session would cost at API prices (it is
    /// not billed). `context_tokens`: the latest request's whole prompt
    /// (input + cache read + cache write), the conversation's current size;
    /// 0 if the CLI does not say (Codex reports per turn only).
    SubscriptionUsage { total: Usage, turns: u64, api_equivalent_usd: Option<f64>, model: String, context_tokens: u64 },
    /// Steps of this message so far and its step limit (API requests, or a
    /// CLI's tool calls), whenever the count changes.
    Steps { used: u32, limit: u32 },
    /// A request failed and is retried after `delay`. With
    /// `discard_partial`, text streamed since the last RequestStart is void.
    Retrying { attempt: u32, max_attempts: u32, delay: Duration, reason: String, discard_partial: bool },
    /// The request was declined. Show `explanation` if present.
    Refusal { category: Option<String>, explanation: Option<String> },
    /// A server-side fallback model took over.
    Fallback { from: String, to: String },
    /// The server summarised earlier context.
    Compaction,
    /// Something the user should know (budget reached, truncation...).
    Notice(String),
    Error { message: String, retryable: bool },
    Done(StopKind),
}

/// The result of a `send`.
#[derive(Clone, Debug, PartialEq)]
pub struct SendOutcome {
    pub stop: StopKind,
    /// The text of the last response.
    pub text: String,
    /// Estimated cost of this send.
    pub cost_usd: f64,
    pub requests: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DesignerError {
    NoCredentials(String),
    Api(String),
    Io(String),
}

impl std::fmt::Display for DesignerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DesignerError::NoCredentials(m) | DesignerError::Api(m) | DesignerError::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for DesignerError {}

/// Decides whether a tool call that writes files or runs long may go
/// ahead. Called on a worker thread (it may block, e.g. waiting for a
/// dialog; resolve pending dialogs as Deny when the user cancels).
pub trait ApprovalPolicy: Send + Sync {
    fn approve(&self, request: &ApprovalRequest) -> Approval;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approval {
    Allow,
    Deny(String),
}

/// Allows everything (the default).
pub struct AllowAll;

impl ApprovalPolicy for AllowAll {
    fn approve(&self, _: &ApprovalRequest) -> Approval {
        Approval::Allow
    }
}

impl<F: Fn(&ApprovalRequest) -> Approval + Send + Sync> ApprovalPolicy for F {
    fn approve(&self, request: &ApprovalRequest) -> Approval {
        self(request)
    }
}

/// Stops a running `send` from another thread.
#[derive(Clone)]
pub struct CancelHandle {
    tx: Arc<watch::Sender<bool>>,
    /// The workspace's flag that stops a long-running tool.
    machine: Arc<AtomicBool>,
    /// A send is running (only then is the machine flag raised, so a
    /// late cancel cannot stop the app's own later tool calls).
    running: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
}

impl CancelHandle {
    fn new(machine: Arc<AtomicBool>) -> Self {
        let (tx, _) = watch::channel(false);
        Self { tx: Arc::new(tx), machine, running: Arc::default(), closed: Arc::default() }
    }

    /// Permanently stop this session, including a send queued before it closed.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.cancel();
    }

    pub fn cancel(&self) {
        self.tx.send_replace(true);
        if self.running.load(Ordering::SeqCst) {
            self.machine.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    fn begin(&self) {
        self.tx.send_replace(false);
        self.machine.store(false, Ordering::Relaxed);
        self.running.store(true, Ordering::SeqCst);
        if self.closed.load(Ordering::SeqCst) {
            self.cancel();
        }
    }

    fn end(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.machine.store(false, Ordering::Relaxed);
    }

    async fn wait(&self) {
        let mut rx = self.tx.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }
}

/// Usage and cost since the conversation started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub usage: Usage,
    pub cost_usd: f64,
    pub requests: u64,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    format: u32,
    model: String,
    /// Hash of the system prompt and tools the thinking blocks are bound to.
    prefix_hash: String,
    #[serde(default)]
    drop_old_thinking: bool,
    #[serde(default = "yes")]
    system_role: bool,
    messages: Vec<Value>,
    totals: Totals,
}

/// Keep the tool call and its text in history, but make a Studio window
/// visible to the provider only for the message it was attached to.
fn forget_studio_images(messages: &mut [Value]) {
    let mut studio_calls = HashSet::new();
    for message in messages {
        let Some(blocks) = message.get_mut("content").and_then(Value::as_array_mut) else { continue };
        for block in blocks {
            if block["type"] == "tool_use" && block["name"] == "studio_view" {
                if let Some(id) = block["id"].as_str() {
                    studio_calls.insert(id.to_owned());
                }
            } else if block["type"] == "tool_result"
                && block["tool_use_id"].as_str().is_some_and(|id| studio_calls.contains(id))
                && let Some(parts) = block.get_mut("content").and_then(Value::as_array_mut)
            {
                for part in parts.iter_mut().filter(|p| p["type"] == "image") {
                    *part = json!({"type": "text", "text": "(Studio window attachment expired.)"});
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn close_project_cancellation_survives_send_startup() {
    let machine = Arc::new(AtomicBool::new(false));
    let handle = CancelHandle::new(machine.clone());
    handle.cancel();
    handle.begin();
    assert!(!handle.is_cancelled(), "a new turn can follow Stop");
    handle.end();
    handle.close();
    handle.begin();
    assert!(handle.is_cancelled() && machine.load(Ordering::SeqCst));
    handle.end();
    assert!(!machine.load(Ordering::SeqCst));
}

#[cfg(test)]
#[test]
fn studio_window_expires_without_losing_other_tool_images() {
    let mut messages = vec![
        json!({"role":"assistant","content":[
            {"type":"tool_use","id":"ordinary","name":"screenshot"},
            {"type":"tool_use","id":"attachment","name":"studio_view"}]}),
        json!({"role":"user","content":[
            {"type":"tool_result","tool_use_id":"ordinary","content":[{"type":"image","source":{"data":"emulated"}}]},
            {"type":"tool_result","tool_use_id":"attachment","content":[{"type":"image","source":{"data":"window"}}]}]}),
    ];
    forget_studio_images(&mut messages);
    let content = &messages[1]["content"];
    assert_eq!(content[0]["content"][0]["source"]["data"], "emulated");
    assert_eq!(content[1]["content"][0]["type"], "text");
    assert!(content[1]["content"][0].get("source").is_none());
}

fn yes() -> bool {
    true
}

fn fnv(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// One designer conversation on a workspace.
pub struct DesignerSession {
    config: DesignerConfig,
    registry: Arc<Registry>,
    ws: SharedWorkspace,
    tools_json: Vec<Value>,
    prefix_hash: String,
    messages: Vec<Value>,
    totals: Totals,
    drop_old_thinking: bool,
    system_role: bool,
    approval: Arc<dyn ApprovalPolicy>,
    cancel: CancelHandle,
    client: reqwest::Client,
    rt: Option<Arc<tokio::runtime::Runtime>>,
    oauth_cache: Option<(String, Instant)>,
    rng: u64,
    /// The model or effort changed since the last request: the next one
    /// reads no cache (said in its notice).
    switched: bool,
}

impl DesignerSession {
    /// A session on `workspace`; resumes the saved conversation if
    /// `config.resume`.
    pub fn new(config: DesignerConfig, workspace: SharedWorkspace) -> Result<DesignerSession, DesignerError> {
        let registry = Arc::new(Registry::designer());
        let tools_json: Vec<Value> = registry
            .advertised_tools()
            .map(|t| {
                let mut v = json!({"name": t.name, "description": t.description, "input_schema": t.schema});
                if config.eager_input_streaming {
                    v["eager_input_streaming"] = json!(true);
                }
                v
            })
            .collect();
        let prefix_hash = fnv(format!("{}\n{}", prompt::SYSTEM_PROMPT, serde_json::to_string(&tools_json).unwrap_or_default()).as_bytes());
        // reqwest is built without a crypto provider: use ring (an already
        // installed process default is fine too).
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut builder = reqwest::Client::builder();
        if config.chat.is_some() {
            let u = reqwest::Url::parse(&config.base_url).map_err(|_| DesignerError::Api("Invalid model server URL".into()))?;
            let local = matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
            let local_only = matches!(config.chat, Some(ChatProtocol::Ollama | ChatProtocol::Local));
            if (local_only && !local) || (!local && u.scheme() != "https")
                || !matches!(u.scheme(), "http" | "https") || !u.username().is_empty()
                || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
                return Err(DesignerError::Api("Use a loopback server or a hosted HTTPS API base without embedded credentials.".into()));
            }
            builder = builder.redirect(reqwest::redirect::Policy::none());
            if local { builder = builder.no_proxy(); }
        }
        let client = builder
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(config.read_timeout)
            .user_agent(concat!("ferrite-ai/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| DesignerError::Io(e.to_string()))?;
        let machine_cancel = workspace.lock().unwrap_or_else(|e| e.into_inner()).cancel.clone();
        let system_role = config.chat.is_none();
        let mut s = DesignerSession {
            config,
            registry,
            ws: workspace,
            tools_json,
            prefix_hash,
            messages: Vec::new(),
            totals: Totals::default(),
            drop_old_thinking: false,
            system_role,
            approval: Arc::new(AllowAll),
            cancel: CancelHandle::new(machine_cancel),
            client,
            rt: None,
            oauth_cache: None,
            rng: Instant::now().elapsed().as_nanos() as u64 ^ 0x9E3779B97F4A7C15,
            switched: false,
        };
        if s.config.resume {
            s.load()?;
        }
        Ok(s)
    }

    pub fn set_approval_policy(&mut self, policy: Arc<dyn ApprovalPolicy>) {
        self.approval = policy;
    }

    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn workspace(&self) -> &SharedWorkspace {
        &self.ws
    }

    pub fn config(&self) -> &DesignerConfig {
        &self.config
    }

    /// Use this model and effort from the next request on (the panel's
    /// speed modes; empty keeps the current value). The conversation goes
    /// on unchanged: caches are per model (and a different top-level effort
    /// misses the conversation's cache), so the first request after a
    /// change re-reads the conversation once without the cache, and the API
    /// drops thinking blocks the new model cannot read.
    pub fn set_model_effort(&mut self, model: &str, effort: &str) {
        let (model, effort) = (model.trim(), effort.trim());
        if !model.is_empty() && model != self.config.model {
            self.config.model = model.into();
            self.switched = !self.messages.is_empty();
        }
        if !effort.is_empty() && effort != self.config.effort {
            self.config.effort = effort.into();
            self.switched = !self.messages.is_empty();
        }
    }

    /// The conversation as sent to the API (user/assistant/system messages
    /// with all content blocks), e.g. to show a resumed conversation.
    pub fn messages(&self) -> &[Value] {
        &self.messages
    }

    pub fn totals(&self) -> Totals {
        self.totals
    }

    /// Start a new conversation (the old one is kept as
    /// `.ferrite/conversation-<n>.json`).
    pub fn reset(&mut self) -> Result<(), DesignerError> {
        let file = self.history_file();
        if self.config.persist && !self.messages.is_empty() {
            let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            let stem = file.strip_suffix(".json").unwrap_or(&file);
            let mut n = 1;
            while ws.resolve_internal(&format!("{stem}-{n}.json")).is_ok_and(|p| p.exists()) {
                n += 1;
            }
            ws.rename_internal(&file, &format!("{stem}-{n}.json")).map_err(DesignerError::Io)?;
        }
        self.messages.clear();
        self.totals = Totals::default();
        self.drop_old_thinking = false;
        Ok(())
    }

    fn history_file(&self) -> String {
        if self.config.chat.is_some() {
            format!(".ferrite/chat-{}.json", fnv(self.config.base_url.trim_end_matches('/').as_bytes()))
        } else { CONVERSATION_FILE.into() }
    }

    fn load(&mut self) -> Result<(), DesignerError> {
        let file = self.history_file();
        let data = {
            let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            let path = ws.resolve_internal(&file).map_err(DesignerError::Io)?;
            if !path.exists() {
                return Ok(());
            }
            ws.read_internal(&file).map_err(DesignerError::Io)?
        };
        let text = String::from_utf8(data).map_err(|_| DesignerError::Io(format!("{file} is not UTF-8")))?;
        let saved: Saved = serde_json::from_str(&text).map_err(|e| DesignerError::Io(format!("{file}: {e}")))?;
        self.messages = saved.messages;
        forget_studio_images(&mut self.messages);
        self.totals = saved.totals;
        self.system_role = saved.system_role;
        // Thinking blocks are bound to the system prompt and tools they
        // were produced under; if those changed (a new version of Ferrite),
        // ask the API to drop the old blocks instead of failing.
        self.drop_old_thinking = saved.drop_old_thinking || saved.prefix_hash != self.prefix_hash;
        Ok(())
    }

    fn save(&self) {
        if !self.config.persist {
            return;
        }
        let mut messages = self.messages.clone();
        forget_studio_images(&mut messages);
        let saved = Saved {
            format: 1,
            model: self.config.model.clone(),
            prefix_hash: self.prefix_hash.clone(),
            drop_old_thinking: self.drop_old_thinking,
            system_role: self.system_role,
            messages,
            totals: self.totals,
        };
        if let Ok(text) = serde_json::to_vec(&saved) {
            let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            let _ = ws.write_internal(&self.history_file(), &text);
        }
    }

    /// Run the loop for one user message. Blocks; call it from a worker
    /// thread (not from inside a tokio runtime: use `send_async` there).
    pub fn send(&mut self, user_message: &str, on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        self.send_blocks(vec![json!({"type": "text", "text": user_message})], on_event)
    }

    /// Like `send` with any user content blocks (text, images).
    pub fn send_blocks(&mut self, blocks: Vec<Value>, on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        let rt = match &self.rt {
            Some(rt) => rt.clone(),
            None => {
                let rt = Arc::new(
                    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| DesignerError::Io(e.to_string()))?,
                );
                self.rt = Some(rt.clone());
                rt
            }
        };
        rt.block_on(self.send_blocks_async(blocks, on_event))
    }

    pub async fn send_async(&mut self, user_message: &str, on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        self.send_blocks_async(vec![json!({"type": "text", "text": user_message})], on_event).await
    }

    pub async fn send_blocks_async(
        &mut self,
        blocks: Vec<Value>,
        on_event: impl FnMut(DesignerEvent) + Send,
    ) -> Result<SendOutcome, DesignerError> {
        // Also handles an async caller that dropped its preceding send.
        forget_studio_images(&mut self.messages);
        self.cancel.begin();
        let r = self.run_loop(blocks, on_event).await;
        forget_studio_images(&mut self.messages);
        self.ws.lock().unwrap_or_else(|e| e.into_inner()).set_studio_view(None);
        self.cancel.end();
        r
    }

    async fn run_loop(&mut self, blocks: Vec<Value>, mut on_event: impl FnMut(DesignerEvent) + Send) -> Result<SendOutcome, DesignerError> {
        let created_user = self.push_user(blocks);
        self.save();
        let mut requests = 0u32;
        let mut send_cost = 0.0;
        let mut warned = false;
        let mut continuations = 0;
        let mut merge_next = false;
        let mut truncations = 0;
        let mut last_text = String::new();
        let finish = |stop: StopKind, text: String, cost: f64, n: u32, on_event: &mut (dyn FnMut(DesignerEvent) + Send)| {
            on_event(DesignerEvent::Done(stop.clone()));
            Ok(SendOutcome { stop, text, cost_usd: cost, requests: n })
        };
        loop {
            if self.cancel.is_cancelled() {
                return finish(StopKind::Cancelled, last_text, send_cost, requests, &mut on_event);
            }
            let max_steps = self.config.max_requests_per_send.max(1);
            if requests >= max_steps {
                on_event(DesignerEvent::Notice(step_limit_notice(max_steps)));
                return finish(StopKind::RequestBudget, last_text, send_cost, requests, &mut on_event);
            }
            if max_steps > 2 && requests + 1 == max_steps {
                // Graceful: the last request sums up instead of starting more work.
                self.push_reminder(&format!(
                    "This is the last step of this message (its step limit is {max_steps}). Do not call more tools: summarise what you did, what works, and what's next; the person can say continue."
                ));
            }
            if let Some(budget) = self.config.max_cost_per_send_usd {
                if send_cost >= budget {
                    on_event(DesignerEvent::Notice(format!(
                        "stopped: this message has used about ${send_cost:.2} of its ${budget:.2} budget; say \"continue\" to go on"
                    )));
                    return finish(StopKind::CostBudget, last_text, send_cost, requests, &mut on_event);
                }
                if !warned && send_cost >= 0.8 * budget {
                    warned = true;
                    self.push_reminder(&format!(
                        "The cost budget for this request is nearly used (about ${send_cost:.2} of ${budget:.2}). Finish the current step, then stop and summarise what is done and what remains."
                    ));
                }
            }
            requests += 1;
            on_event(DesignerEvent::RequestStart { request: requests });
            on_event(DesignerEvent::Steps { used: requests, limit: max_steps });
            let msg = match self.call_api(&mut on_event).await {
                Ok(m) => m,
                Err(CallOutcome::Cancelled) => {
                    on_event(DesignerEvent::Notice("cancelled".into()));
                    return finish(StopKind::Cancelled, last_text, send_cost, requests, &mut on_event);
                }
                Err(CallOutcome::Failed(e, retryable)) => {
                    on_event(DesignerEvent::Error { message: e.to_string(), retryable });
                    on_event(DesignerEvent::Done(StopKind::Error));
                    return Err(e);
                }
            };
            // Usage and cost.
            let model = if msg.model.is_empty() { self.config.model.clone() } else { msg.model.clone() };
            let cost = if self.config.chat.is_some() && self.config.price.is_none() { 0.0 } else { pricing::response_cost(&model, &msg.usage, &msg.iterations, self.config.price) };
            send_cost += cost;
            self.totals.usage.add(&msg.usage);
            self.totals.cost_usd += cost;
            self.totals.requests += 1;
            on_event(DesignerEvent::Usage {
                request: msg.usage,
                request_cost_usd: cost,
                total: self.totals.usage,
                total_cost_usd: self.totals.cost_usd,
                model: model.clone(),
            });
            let switched = std::mem::take(&mut self.switched);
            if self.config.chat.is_none() && self.totals.requests > 1 && msg.usage.cache_read_input_tokens == 0 && msg.usage.prompt_tokens() > 4096 {
                on_event(DesignerEvent::Notice(if switched {
                    format!("{model} / effort {}: the first request after the switch re-read the conversation without the cache (once)", self.config.effort)
                } else {
                    "the prompt cache was not read on this request (cache_read_input_tokens = 0)".into()
                }));
            }
            let stop = msg.stop_reason.clone().unwrap_or_else(|| "end_turn".into());
            // A refusal: never run its tools, show the message.
            if stop == "refusal" {
                let details = msg.stop_details.clone().unwrap_or(Value::Null);
                on_event(DesignerEvent::Refusal {
                    category: details.get("category").and_then(Value::as_str).map(str::to_string),
                    explanation: details.get("explanation").and_then(Value::as_str).map(str::to_string),
                });
                if created_user && requests == 1 {
                    // Nothing was answered: drop the declined message so the
                    // person can rephrase it.
                    self.messages.pop();
                } else {
                    let texts: Vec<Value> = msg
                        .content
                        .iter()
                        .filter(|b| b["type"] == "text" && b["text"].as_str().is_some_and(|t| !t.trim().is_empty()))
                        .map(|b| json!({"type": "text", "text": b["text"]}))
                        .collect();
                    let content = if texts.is_empty() { vec![json!({"type": "text", "text": "(declined)"})] } else { texts };
                    self.messages.push(json!({"role": "assistant", "content": content}));
                }
                self.save();
                return finish(StopKind::Refusal, last_text, send_cost, requests, &mut on_event);
            }
            // The content to keep: after a mid-output fallback, only text
            // from before the last fallback block is echoed back.
            let boundary = msg.content.iter().rposition(|b| b["type"] == "fallback");
            let keep: Vec<usize> = (0..msg.content.len())
                .filter(|&i| boundary.is_none_or(|bi| i >= bi || msg.content[i]["type"] == "text"))
                .collect();
            let content: Vec<Value> = keep.iter().map(|&i| msg.content[i].clone()).collect();
            let text: String = content.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("");
            if !text.is_empty() {
                last_text = text;
            }
            let calls: Vec<(String, String, ToolInput)> = keep
                .iter()
                .filter(|&&i| msg.content[i]["type"] == "tool_use")
                .map(|&i| {
                    let b = &msg.content[i];
                    (
                        b["id"].as_str().unwrap_or_default().to_string(),
                        b["name"].as_str().unwrap_or_default().to_string(),
                        msg.tool_inputs.get(i).cloned().flatten().unwrap_or(ToolInput::Valid(b["input"].clone())),
                    )
                })
                .collect();
            if merge_next && self.messages.last().is_some_and(|m| m["role"] == "assistant") {
                // The continuation of a paused turn is the same turn.
                if let Some(Value::Array(c)) = self.messages.last_mut().map(|m| &mut m["content"]) {
                    c.extend(content);
                }
            } else {
                self.messages.push(json!({"role": "assistant", "content": content}));
            }
            merge_next = stop == "pause_turn";
            self.save();
            match stop.as_str() {
                "tool_use" if !calls.is_empty() => {
                    // Past the step limit nothing more runs (as with the CLIs' MCP server).
                    let refuse = (requests >= max_steps).then(|| crate::mcp::step_limit_message(max_steps));
                    let results = self.run_tools(calls, refuse.as_deref(), &mut on_event).await;
                    self.messages.push(json!({"role": "user", "content": results}));
                    self.save();
                }
                "pause_turn" => {
                    continuations += 1;
                    if continuations > 5 {
                        on_event(DesignerEvent::Notice("the server paused the turn too many times".into()));
                        return finish(StopKind::Other("pause_turn".into()), last_text, send_cost, requests, &mut on_event);
                    }
                    continue;
                }
                "max_tokens" if !calls.is_empty() => {
                    // A tool call cut off at max_tokens: run none of this
                    // turn's calls (the last one is incomplete) and say why.
                    truncations += 1;
                    let note = format!(
                        "Not run: your response hit the max_tokens limit ({}) while writing tool calls, so this input may be incomplete. Re-issue the call; split large files into smaller write_file/patch_file calls.",
                        self.config.max_tokens
                    );
                    let results = self.run_tools(calls, Some(&note), &mut on_event).await;
                    self.messages.push(json!({"role": "user", "content": results}));
                    self.save();
                    if truncations > 2 {
                        on_event(DesignerEvent::Notice("responses keep hitting max_tokens; stopping".into()));
                        return finish(StopKind::MaxTokens, last_text, send_cost, requests, &mut on_event);
                    }
                }
                "max_tokens" => {
                    on_event(DesignerEvent::Notice("the reply was cut off at max_tokens; say \"continue\" to let it go on".into()));
                    return finish(StopKind::MaxTokens, last_text, send_cost, requests, &mut on_event);
                }
                "model_context_window_exceeded" => {
                    on_event(DesignerEvent::Notice("the conversation no longer fits the model's context window; start a new conversation".into()));
                    return finish(StopKind::ContextWindow, last_text, send_cost, requests, &mut on_event);
                }
                "end_turn" | "stop_sequence" | "tool_use" => {
                    return finish(StopKind::EndTurn, last_text, send_cost, requests, &mut on_event);
                }
                other => {
                    on_event(DesignerEvent::Notice(format!("stopped: {other}")));
                    return finish(StopKind::Other(other.to_string()), last_text, send_cost, requests, &mut on_event);
                }
            }
        }
    }

    /// Add the user's content: a new user message, or appended to an
    /// unanswered one (after a cancel or error) so roles still alternate.
    /// Returns true if a new message was created.
    fn push_user(&mut self, blocks: Vec<Value>) -> bool {
        // A system note left unanswered (the request after it failed or
        // was cancelled) may not be followed by a user message.
        while self.messages.last().is_some_and(|m| m["role"] == "system") {
            self.messages.pop();
        }
        if let Some(last) = self.messages.last_mut()
            && last["role"] == "user"
        {
            match &mut last["content"] {
                Value::Array(c) => c.extend(blocks),
                other => {
                    let prev = json!({"type": "text", "text": other.as_str().unwrap_or_default()});
                    *other = Value::Array(std::iter::once(prev).chain(blocks).collect());
                }
            }
            return false;
        }
        self.messages.push(json!({"role": "user", "content": blocks}));
        true
    }

    /// An operator note for the model, after the latest user message (a
    /// mid-conversation system message where supported).
    fn push_reminder(&mut self, text: &str) {
        if self.system_role {
            self.messages.push(json!({"role": "system", "content": text}));
        } else if let Some(Value::Array(c)) = self.messages.last_mut().map(|m| &mut m["content"]) {
            c.push(json!({"type": "text", "text": format!("<system-reminder>{text}</system-reminder>")}));
        }
    }

    /// Models without mid-conversation system messages: fold them into
    /// the user message before them.
    fn fold_system_messages(&mut self) {
        let mut out: Vec<Value> = Vec::new();
        for m in self.messages.drain(..) {
            if m["role"] == "system" {
                let text = m["content"].as_str().map(str::to_string).unwrap_or_else(|| m["content"].to_string());
                if let Some(Value::Array(c)) = out.last_mut().map(|p| &mut p["content"]) {
                    c.push(json!({"type": "text", "text": format!("<system-reminder>{text}</system-reminder>")}));
                }
                continue;
            }
            out.push(m);
        }
        self.messages = out;
        self.system_role = false;
    }

    fn credentials(&mut self) -> Result<(Vec<(String, String)>, bool), DesignerError> {
        let bearer = |t: &str| vec![("authorization".to_string(), format!("Bearer {t}"))];
        match &self.config.credentials {
            Credentials::ApiKey(k) => Ok((vec![("x-api-key".into(), k.clone())], false)),
            Credentials::OAuthToken(t) => Ok((bearer(t), true)),
            Credentials::Auto => {
                if let Ok(k) = std::env::var("ANTHROPIC_API_KEY")
                    && !k.trim().is_empty()
                {
                    return Ok((vec![("x-api-key".into(), k.trim().to_string())], false));
                }
                if let Some((t, at)) = &self.oauth_cache
                    && at.elapsed() < Duration::from_secs(240)
                {
                    return Ok((bearer(t), true));
                }
                let out = std::process::Command::new("ant").args(["auth", "print-credentials", "--access-token"]).output();
                match out {
                    Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty() => {
                        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        self.oauth_cache = Some((t.clone(), Instant::now()));
                        Ok((bearer(&t), true))
                    }
                    _ => Err(DesignerError::NoCredentials(
                        "no Claude API credentials: set ANTHROPIC_API_KEY, pass an API key in the designer settings, or log in with `ant auth login`".into(),
                    )),
                }
            }
        }
    }

    fn request_body(&self) -> Value {
        let c = &self.config;
        let mut b = json!({
            "model": c.model,
            "max_tokens": c.max_tokens,
            "stream": true,
            "system": [{"type": "text", "text": prompt::SYSTEM_PROMPT, "cache_control": {"type": "ephemeral"}}],
            "tools": self.tools_json,
            "messages": self.messages,
            "thinking": {"type": "adaptive", "display": c.thinking_display},
            "output_config": {"effort": c.effort},
            // Automatic caching of the growing conversation tail.
            "cache_control": {"type": "ephemeral"},
        });
        if c.fallbacks {
            b["fallbacks"] = json!("default");
        }
        if c.compaction {
            b["context_management"] = json!({"edits": [{"type": "compact_20260112"}]});
        }
        if self.drop_old_thinking {
            b["thinking"]["block_binding"] = json!({"prefix_mismatch_behavior": "drop_block"});
        }
        b
    }

    fn headers(&mut self) -> Result<Vec<(String, String)>, DesignerError> {
        let (mut h, oauth) = self.credentials()?;
        h.push(("anthropic-version".into(), API_VERSION.into()));
        h.push(("content-type".into(), "application/json".into()));
        let mut betas: Vec<String> = Vec::new();
        if self.config.fallbacks {
            betas.push(BETA_FALLBACK.into());
        }
        if self.config.compaction {
            betas.push(BETA_COMPACTION.into());
        }
        if self.drop_old_thinking {
            betas.push(BETA_BINDING.into());
        }
        if oauth {
            betas.push(BETA_OAUTH.into());
        }
        betas.extend(self.config.extra_betas.iter().cloned());
        if !betas.is_empty() {
            h.push(("anthropic-beta".into(), betas.join(",")));
        }
        Ok(h)
    }

    fn backoff(&mut self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(ra) = retry_after {
            return ra.min(Duration::from_secs(600));
        }
        let base = self.config.retry_base_delay.as_secs_f64() * 2f64.powi(attempt.saturating_sub(1).min(16) as i32);
        // Jitter 75-100 %.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        let j = 0.75 + 0.25 * ((self.rng >> 11) as f64 / (1u64 << 53) as f64);
        Duration::from_secs_f64((base * j).min(self.config.max_retry_delay.as_secs_f64()))
    }

    /// One request with retries.
    async fn call_api(&mut self, on_event: &mut (dyn FnMut(DesignerEvent) + Send)) -> Result<Streamed, CallOutcome> {
        let url = format!("{}/v1/messages", self.config.base_url.trim_end_matches('/'));
        let mut attempt = 0u32;
        let mut binding_retry = false;
        let mut system_retry = false;
        let mut auth_retry = false;
        loop {
            attempt += 1;
            let (headers, body) = if self.config.chat.is_some() {
                (vec![], chat::body(&self.config.model, &self.messages, &self.tools_json, self.config.model_images, self.config.max_tokens, self.config.base_url == "https://api.openai.com/v1"))
            } else { (self.headers().map_err(|e| CallOutcome::Failed(e, false))?, self.request_body()) };
            let mut forward = |d: Delta| match d {
                Delta::BlockStart { block, .. } => match block["type"].as_str() {
                    Some("tool_use") => on_event(DesignerEvent::ToolCallStart {
                        id: block["id"].as_str().unwrap_or_default().into(),
                        name: block["name"].as_str().unwrap_or_default().into(),
                    }),
                    Some("fallback") => on_event(DesignerEvent::Fallback {
                        from: block["from"]["model"].as_str().unwrap_or_default().into(),
                        to: block["to"]["model"].as_str().unwrap_or_default().into(),
                    }),
                    Some("compaction") => on_event(DesignerEvent::Compaction),
                    _ => {}
                },
                Delta::Text(t) => on_event(DesignerEvent::TextDelta(t)),
                Delta::Thinking(t) => on_event(DesignerEvent::ThinkingDelta(t)),
                Delta::ToolInput { id, partial_json } => on_event(DesignerEvent::ToolInputDelta { id, partial_json }),
            };
            let cancel = self.cancel.clone();
            let r = if self.config.chat.is_some() {
                chat::call(&self.client,&self.config,&body,cancel.wait(),&mut forward).await
            } else { api::stream_once(&self.client, &url, &headers, &body, cancel.wait(), &mut forward).await };
            let e = match r {
                Ok(m) => return Ok(m),
                Err(CallError::Cancelled) => return Err(CallOutcome::Cancelled),
                Err(e) => e,
            };
            if let CallError::Http { status: 400, message, .. } = &e {
                let m = message.to_ascii_lowercase();
                if !binding_retry && m.contains("signature") && m.contains("thinking") {
                    // History thinking blocks bound to another prefix: let
                    // the API drop them (and keep doing so).
                    binding_retry = true;
                    self.drop_old_thinking = true;
                    on_event(DesignerEvent::Notice("earlier reasoning blocks no longer match this conversation; retrying without them".into()));
                    continue;
                }
                if !system_retry && m.contains("role 'system'") {
                    system_retry = true;
                    self.fold_system_messages();
                    continue;
                }
            }
            if matches!(e, CallError::Http { status: 401, .. }) && self.oauth_cache.is_some() && !auth_retry {
                // The CLI's short-lived token expired: fetch a fresh one.
                auth_retry = true;
                self.oauth_cache = None;
                continue;
            }
            let retryable = e.retryable();
            if retryable && attempt <= self.config.max_retries {
                let ra = match &e {
                    CallError::Http { retry_after, .. } => *retry_after,
                    _ => None,
                };
                let delay = self.backoff(attempt, ra);
                on_event(DesignerEvent::Retrying {
                    attempt,
                    max_attempts: self.config.max_retries,
                    delay,
                    reason: e.message(),
                    discard_partial: matches!(e, CallError::Stream { .. }),
                });
                let cancel = self.cancel.clone();
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = cancel.wait() => return Err(CallOutcome::Cancelled),
                }
                continue;
            }
            let hint = match &e {
                CallError::Http { status: 401, .. } => " (check the API key)",
                CallError::Http { status: 404, .. } => " (check the model name)",
                CallError::Http { status: 413, .. } => " (the conversation is too large: start a new one)",
                _ => "",
            };
            return Err(CallOutcome::Failed(DesignerError::Api(format!("{}{hint}", e.message())), retryable));
        }
    }

    /// Run a turn's tool calls one after another (they share the machine)
    /// and return their tool_result blocks in call order. With `refuse`,
    /// none runs and each gets that error.
    async fn run_tools(
        &mut self,
        calls: Vec<(String, String, ToolInput)>,
        refuse: Option<&str>,
        on_event: &mut (dyn FnMut(DesignerEvent) + Send),
    ) -> Vec<Value> {
        let mut results = Vec::new();
        for (id, mut name, input) in calls {
            let out = if let Some(why) = refuse {
                ToolOutput::error(why)
            } else if self.cancel.is_cancelled() {
                ToolOutput::error("Not run: the user cancelled.")
            } else {
                match input {
                    ToolInput::Invalid(raw) => {
                        ToolOutput::error(serde_json::to_string(&json!({"INVALID_JSON": raw})).unwrap_or_default())
                    }
                    ToolInput::Valid(v) => match self.registry.resolve_call(name.clone(), v) {
                        Err(e) => ToolOutput::error(format!("invalid input for {name}: {e}")),
                        Ok((actual, v)) => {
                            name = actual;
                            on_event(DesignerEvent::ToolCallReady { id: id.clone(), name: name.clone(), input: v.clone() });
                            self.approve_and_run(&id, &name, v, on_event).await
                        }
                    },
                }
            };
            let images: Vec<Thumbnail> = out.images().filter_map(|png| thumbnail(png, self.config.thumbnail_width)).collect();
            on_event(DesignerEvent::ToolResult { id: id.clone(), name: name.clone(), is_error: out.is_error, text: out.text_content(), images });
            results.push(tool_result_json(&id, &out));
        }
        results
    }

    async fn approve_and_run(&mut self, id: &str, name: &str, input: Value, on_event: &mut (dyn FnMut(DesignerEvent) + Send)) -> ToolOutput {
        let requests = {
            let ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            self.registry.approvals(&ws, name, &input)
        };
        if !requests.is_empty() {
            // The policy may block (a dialog): ask on a blocking thread,
            // without holding the workspace lock.
            let policy = self.approval.clone();
            let reqs = requests.clone();
            let verdicts = tokio::task::spawn_blocking(move || reqs.iter().map(|r| policy.approve(r)).collect::<Vec<_>>())
                .await
                .unwrap_or_else(|_| vec![Approval::Deny("the approval check failed".into())]);
            for (req, v) in requests.into_iter().zip(verdicts) {
                if let Approval::Deny(reason) = v {
                    on_event(DesignerEvent::ApprovalDenied { id: id.into(), name: name.into(), request: req.clone(), reason: reason.clone() });
                    return denied_output(&req, &reason);
                }
            }
        }
        if self.cancel.is_cancelled() {
            return ToolOutput::error("Not run: the user cancelled.");
        }
        let registry = self.registry.clone();
        let ws = self.ws.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            let mut ws = ws.lock().unwrap_or_else(|e| e.into_inner());
            registry.call(&mut ws, &name, &input)
        })
        .await
        .unwrap_or_else(|e| ToolOutput::error(format!("tool task failed: {e}")))
    }
}

/// The notice when a message stops at its step limit (all backends).
pub fn step_limit_notice(limit: u32) -> String {
    format!("Step limit reached ({limit} steps) — type continue to go on")
}

enum CallOutcome {
    Cancelled,
    Failed(DesignerError, bool),
}

/// The tool result the model gets for a refused call (API loop and MCP).
pub(crate) fn denied_output(req: &ApprovalRequest, reason: &str) -> ToolOutput {
    ToolOutput::error(format!(
        "Not run: the user did not allow this ({}){}",
        req.summary,
        if reason.is_empty() { String::new() } else { format!(": {reason}") }
    ))
}

/// A tool output as a Messages API tool_result block (images as base64
/// PNG image blocks).
pub fn tool_result_json(id: &str, out: &ToolOutput) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut content: Vec<Value> = out
        .content
        .iter()
        .map(|c| match c {
            Content::Text(t) => json!({"type": "text", "text": t}),
            Content::Image { png, .. } => json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64.encode(png)}}),
        })
        .collect();
    if content.is_empty() {
        content.push(json!({"type": "text", "text": "(no output)"}));
    }
    let mut v = json!({"type": "tool_result", "tool_use_id": id, "content": content});
    if out.is_error {
        v["is_error"] = json!(true);
    }
    v
}

/// A box-filtered thumbnail at most `max_w` wide.
pub fn thumbnail(png: &[u8], max_w: u32) -> Option<Thumbnail> {
    let img = zx_gfx::Image::decode_png(png).ok()?;
    let f = (img.width as u32).div_ceil(max_w.max(1)).max(1) as usize;
    let (w, h) = (img.width / f, img.height / f);
    let mut out = zx_gfx::Image::new(w.max(1), h.max(1));
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for dy in 0..f {
                for dx in 0..f {
                    let p = img.get(x * f + dx, y * f + dy);
                    for k in 0..4 {
                        acc[k] += p[k] as u32;
                    }
                }
            }
            let n = (f * f) as u32;
            out.set(x, y, [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (acc[3] / n) as u8]);
        }
    }
    Some(Thumbnail { png: out.encode_png(), width: w as u32, height: h as u32, full_png: png.to_vec() })
}
