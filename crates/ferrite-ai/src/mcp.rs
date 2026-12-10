//! The MCP server: the tool registry over the Model Context Protocol
//! (official Rust SDK, `rmcp`), on stdio (for Claude Code / Claude Desktop)
//! or streamable HTTP bound to 127.0.0.1 (so a running Ferrite app can
//! expose its machine).
//!
//! ```no_run
//! # async fn f() -> std::io::Result<()> {
//! use ferrite_ai::{mcp::FerriteMcp, Workspace};
//! let server = FerriteMcp::new(Workspace::new("my-game")?.into_shared());
//! ferrite_ai::mcp::serve_stdio(server).await
//! # }
//! ```
//!
//! A plain server (the `ferrite-mcp` binary) runs every call: MCP clients
//! such as Claude Code ask their user themselves. The desktop app, which
//! drives an AI CLI through this server (see `designer::cli`), adds
//! [`FerriteMcp::with_approval`] (the same approval classifier and policy
//! as the API loop: file writes and long runs wait for the user's answer in
//! the panel; a refusal is an error result the model sees),
//! [`FerriteMcp::with_activity`] (every call's input and output, for the
//! panel's tool cards), [`FerriteMcp::with_cancel`] (the Stop button) and
//! [`FerriteMcp::with_steps`] (the per-message step limit: calls past it are
//! answered with [`step_limit_message`] instead of running).

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, InitializeResult,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool as McpTool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::designer::{Approval, ApprovalPolicy};
use crate::tools::{ApprovalRequest, Content, Effect, Registry, ToolOutput};
use crate::workspace::SharedWorkspace;

/// Instructions sent to MCP clients at initialisation.
pub const INSTRUCTIONS: &str = "Ferrite tools operate on one game project and an emulated ZX Spectrum. Start with \
project_info for the project languages, manifest Kit selection, target and current machine. Use read_manual({}) for the \
guide index, search with query, or read read_manual({\"topic\":\"studio\"}) for Studio procedures. new_project supports \
asm, c and basic. Check bindings with routines, then run_build and play-test with run_frames and screen_text or screenshot. \
studio_view requires an attached Studio window.";

/// The result of a call past the step limit (also the API loop's).
pub fn step_limit_message(limit: u32) -> String {
    format!(
        "Not run: this message's step limit ({limit} steps) is reached. Stop now: summarise what you did, what works, \
         and what's next; the person can say continue."
    )
}

/// The tool calls one message may make ([`FerriteMcp::with_steps`]).
/// Every call counts (refused and invalid ones too); calls past `limit`
/// are not run.
#[derive(Debug)]
pub struct StepBudget {
    limit: u32,
    used: AtomicU32,
}

impl StepBudget {
    pub fn new(limit: u32) -> Arc<StepBudget> {
        Arc::new(StepBudget { limit: limit.max(1), used: AtomicU32::new(0) })
    }

    pub fn limit(&self) -> u32 {
        self.limit
    }

    /// Calls so far (including refused ones).
    pub fn used(&self) -> u32 {
        self.used.load(Ordering::SeqCst)
    }

    /// Calls refused because the limit was reached.
    pub fn over(&self) -> u32 {
        self.used().saturating_sub(self.limit)
    }

    /// Count a call; false: it is past the limit.
    fn take(&self) -> bool {
        self.used.fetch_add(1, Ordering::SeqCst) < self.limit
    }
}

/// What happened to a tool call (see [`FerriteMcp::with_activity`]). `id`
/// is the server's own call id (`mcp-1`, `mcp-2`, ...).
#[derive(Clone, Debug, PartialEq)]
pub enum ToolActivity {
    /// A call arrived (before validation and approval).
    Started { id: String, name: String, input: Value },
    /// The approval policy refused it (a `Finished` error follows).
    Denied { id: String, name: String, request: ApprovalRequest, reason: String },
    /// The result the client receives.
    Finished { id: String, name: String, output: ToolOutput },
}

/// Receives [`ToolActivity`] (called on the server's threads; keep it quick).
pub type ActivitySink = Arc<dyn Fn(ToolActivity) + Send + Sync>;

/// The MCP server handler (cheap to clone; clones share the workspace).
#[derive(Clone)]
pub struct FerriteMcp {
    registry: Arc<Registry>,
    ws: SharedWorkspace,
    cancel: Arc<AtomicBool>,
    approval: Option<Arc<dyn ApprovalPolicy>>,
    activity: Option<ActivitySink>,
    /// Cancelled: running calls stop at the next frame, new ones are refused.
    session: CancellationToken,
    /// One call at a time: calls share the machine, and the panel shows one
    /// approval question at a time.
    gate: Arc<tokio::sync::Mutex<()>>,
    next_id: Arc<std::sync::atomic::AtomicU64>,
    steps: Option<Arc<StepBudget>>,
}

impl FerriteMcp {
    pub fn new(ws: SharedWorkspace) -> FerriteMcp {
        Self::with_registry(ws, Registry::new())
    }

    pub fn designer(ws: SharedWorkspace) -> Self {
        Self::with_registry(ws, Registry::designer())
    }

    fn with_registry(ws: SharedWorkspace, registry: Registry) -> Self {
        let cancel = ws.lock().unwrap_or_else(|e| e.into_inner()).cancel.clone();
        FerriteMcp {
            registry: Arc::new(registry),
            ws,
            cancel,
            approval: None,
            activity: None,
            session: CancellationToken::new(),
            gate: Arc::new(tokio::sync::Mutex::new(())),
            next_id: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            steps: None,
        }
    }

    /// Ask `policy` before calls that write files or run long (the
    /// registry's approval classifier, as in the designer's API loop). A
    /// refused call is not run; the client gets an error result.
    pub fn with_approval(mut self, policy: Arc<dyn ApprovalPolicy>) -> FerriteMcp {
        self.approval = Some(policy);
        self
    }

    /// Report every call's input and result to `sink`.
    pub fn with_activity(mut self, sink: ActivitySink) -> FerriteMcp {
        self.activity = Some(sink);
        self
    }

    /// When `ct` is cancelled, a running call stops at the next frame and
    /// further calls are refused.
    pub fn with_cancel(mut self, ct: CancellationToken) -> FerriteMcp {
        self.session = ct;
        self
    }

    /// Count calls against `budget`; past its limit a call is not run
    /// (nor asked about) and gets [`step_limit_message`] as an error result.
    pub fn with_steps(mut self, budget: Arc<StepBudget>) -> FerriteMcp {
        self.steps = Some(budget);
        self
    }

    pub fn workspace(&self) -> &SharedWorkspace {
        &self.ws
    }

    /// The registry's tools as MCP tool definitions.
    pub fn mcp_tools(&self) -> Vec<McpTool> {
        self.registry
            .advertised_tools()
            .map(|t| {
                let schema = match &t.schema {
                    Value::Object(o) => o.clone(),
                    _ => Default::default(),
                };
                let ann = ToolAnnotations::new()
                    .read_only(t.effect == Effect::ReadOnly)
                    .destructive(t.effect == Effect::Writes)
                    .open_world(false);
                McpTool::new(t.name, t.description, Arc::new(schema)).with_annotations(ann)
            })
            .collect()
    }

    /// Run a tool on a blocking thread (the emulator is CPU-bound). No
    /// approval check: see [`call`](Self::call).
    pub async fn run_tool(&self, name: String, input: Value, ct: CancellationToken) -> ToolOutput {
        let registry = self.registry.clone();
        let ws = self.ws.clone();
        let cancel = self.cancel.clone();
        let session = self.session.clone();
        let session2 = session.clone();
        let task = tokio::task::spawn_blocking(move || {
            let mut ws = ws.lock().unwrap_or_else(|e| e.into_inner());
            // Clear a stale stop first, then look: a stop from now on is
            // raised by the watch below after this point.
            ws.cancel.store(false, Ordering::Relaxed);
            if session2.is_cancelled() {
                return ToolOutput::error(CANCELLED);
            }
            registry.call(&mut ws, &name, &input)
        });
        // A cancelled request (or session) stops a long run at the next frame.
        let watch = tokio::spawn(async move {
            tokio::select! {
                _ = ct.cancelled() => {}
                _ = session.cancelled() => {}
            }
            cancel.store(true, Ordering::Relaxed);
        });
        let out = task.await.unwrap_or_else(|e| ToolOutput::error(format!("tool task failed: {e}")));
        watch.abort();
        out
    }

    /// One tool call as the MCP server handles it: validate, ask the
    /// approval policy (if any), run, report the activity (if wanted).
    pub async fn call(&self, name: String, input: Value, ct: CancellationToken) -> ToolOutput {
        let _gate = tokio::select! {
            g = self.gate.lock() => g,
            _ = ct.cancelled() => return ToolOutput::error(CANCELLED),
            _ = self.session.cancelled() => return ToolOutput::error(CANCELLED),
        };
        let id = format!("mcp-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let report = |a: ToolActivity| {
            if let Some(sink) = &self.activity {
                sink(a);
            }
        };
        let (name, input, invalid) = match self.registry.resolve_call(name.clone(), input.clone()) {
            Ok((target, args)) => (target, args, None),
            Err(e) => (name, input, Some(e)),
        };
        report(ToolActivity::Started { id: id.clone(), name: name.clone(), input: input.clone() });
        let out = if self.session.is_cancelled() {
            ToolOutput::error(CANCELLED)
        } else if let Some(b) = self.steps.as_ref().filter(|b| !b.take()) {
            ToolOutput::error(step_limit_message(b.limit()))
        } else if let Some(e) = invalid {
            ToolOutput::error(format!("invalid input for {name}: {e}"))
        } else {
            match self.check_approval(&name, &input, &ct).await {
                Some((request, reason)) => {
                    let out = crate::designer::denied_output(&request, &reason);
                    report(ToolActivity::Denied { id: id.clone(), name: name.clone(), request, reason });
                    out
                }
                None if self.session.is_cancelled() || ct.is_cancelled() => ToolOutput::error(CANCELLED),
                None => self.run_tool(name.clone(), input, ct).await,
            }
        };
        report(ToolActivity::Finished { id, name, output: out.clone() });
        out
    }

    /// None: nothing to ask, or everything allowed. Some: the refused
    /// request and the reason.
    async fn check_approval(&self, name: &str, input: &Value, ct: &CancellationToken) -> Option<(ApprovalRequest, String)> {
        let policy = self.approval.clone()?;
        let (registry, ws, n, i) = (self.registry.clone(), self.ws.clone(), name.to_string(), input.clone());
        let requests = tokio::task::spawn_blocking(move || {
            let ws = ws.lock().unwrap_or_else(|e| e.into_inner());
            registry.approvals(&ws, &n, &i)
        })
        .await
        .unwrap_or_default();
        if requests.is_empty() {
            return None;
        }
        // The policy blocks until the user answers (on its own thread, the
        // workspace unlocked). Stop answers it with a denial.
        let reqs = requests.clone();
        let ask = tokio::task::spawn_blocking(move || reqs.iter().map(|r| policy.approve(r)).collect::<Vec<_>>());
        let verdicts = tokio::select! {
            v = ask => v.unwrap_or_else(|_| vec![Approval::Deny("the approval check failed".into())]),
            _ = ct.cancelled() => vec![Approval::Deny("cancelled".into())],
            _ = self.session.cancelled() => vec![Approval::Deny("stopped by the user".into())],
        };
        requests.into_iter().zip(verdicts).find_map(|(req, v)| match v {
            Approval::Deny(reason) => Some((req, reason)),
            Approval::Allow => None,
        })
    }
}

const CANCELLED: &str = "Not run: the user cancelled.";

/// A tool output as an MCP result (images as base64 PNG image content).
pub fn to_mcp_result(out: &ToolOutput) -> CallToolResult {
    let b64 = base64::engine::general_purpose::STANDARD;
    let content: Vec<ContentBlock> = out
        .content
        .iter()
        .map(|c| match c {
            Content::Text(t) => ContentBlock::text(t.clone()),
            Content::Image { png, .. } => ContentBlock::image(b64.encode(png), "image/png"),
        })
        .collect();
    if out.is_error { CallToolResult::error(content) } else { CallToolResult::success(content) }
}

impl ServerHandler for FerriteMcp {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("ferrite", env!("CARGO_PKG_VERSION")).with_title("Ferrite ZX Spectrum studio"))
            .with_instructions(if self.registry.get("find_tools").is_some() { "Use find_tools for specialist schemas and use_tool to call them." } else { INSTRUCTIONS })
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.mcp_tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let input = Value::Object(request.arguments.unwrap_or_default());
        let out = self.call(request.name.to_string(), input, context.ct.clone()).await;
        Ok(to_mcp_result(&out).into())
    }
}

/// Serve on stdin/stdout until the client disconnects.
pub async fn serve_stdio(server: FerriteMcp) -> io::Result<()> {
    let running = server.serve(rmcp::transport::stdio()).await.map_err(io::Error::other)?;
    running.waiting().await.map_err(io::Error::other)?;
    Ok(())
}

/// Bind the HTTP port on the loopback interface only.
pub async fn bind_local(port: u16) -> io::Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await
}

/// A new random bearer token for the HTTP transport (128 bits, hex).
pub fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let r = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", r(), r())
}

/// Serve streamable HTTP at `http://127.0.0.1:PORT/mcp` until `ct` is
/// cancelled. Every request must carry `Authorization: Bearer <token>`
/// (other local processes and users can reach a loopback port), only
/// loopback Host headers are accepted (DNS rebinding) and requests carrying
/// a browser Origin are refused.
pub async fn serve_http(server: FerriteMcp, listener: tokio::net::TcpListener, ct: CancellationToken, token: String) -> io::Result<()> {
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        return Err(io::Error::other("the MCP HTTP server only listens on the loopback interface"));
    }
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(["localhost", "127.0.0.1", "::1"].map(String::from).into_iter().chain([
            format!("localhost:{}", addr.port()),
            format!("127.0.0.1:{}", addr.port()),
        ]))
        .enforce_origin_validation()
        .with_cancellation_token(ct.child_token());
    let service: StreamableHttpService<FerriteMcp, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let expected = std::sync::Arc::new(format!("Bearer {token}").into_bytes());
    let router = axum::Router::new().nest_service("/mcp", service).layer(axum::middleware::from_fn(
        move |req: axum::extract::Request, next: axum::middleware::Next| {
            let expected = expected.clone();
            async move {
                let given = req.headers().get(axum::http::header::AUTHORIZATION).map(|v| v.as_bytes()).unwrap_or_default();
                if same(given, &expected) {
                    next.run(req).await
                } else {
                    use axum::response::IntoResponse;
                    (axum::http::StatusCode::UNAUTHORIZED, "missing or wrong bearer token").into_response()
                }
            }
        },
    ));
    // After a stop, connections get a few seconds to finish (a client that
    // died with an open stream must not keep the server up).
    let stop = ct.clone();
    let serve = axum::serve(listener, router).with_graceful_shutdown(async move { stop.cancelled_owned().await });
    tokio::select! {
        r = serve => r,
        _ = async {
            ct.cancelled().await;
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        } => Ok(()),
    }
}

/// Compare without an early exit (no timing hint about the token).
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// An HTTP MCP server running on its own thread (for the desktop app,
/// which has no async runtime): `start`, read `addr`, `stop`.
pub struct McpHttpServer {
    addr: SocketAddr,
    token: String,
    ct: CancellationToken,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl McpHttpServer {
    /// Listen on 127.0.0.1:`port` (0 = any free port).
    pub fn start(server: FerriteMcp, port: u16) -> io::Result<McpHttpServer> {
        // Bound here (std) so that errors are reported to the caller, then
        // served by a runtime of its own on a thread (this works whether
        // or not the caller runs inside a tokio runtime).
        let std_listener = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))?;
        std_listener.set_nonblocking(true)?;
        let addr = std_listener.local_addr()?;
        let ct = CancellationToken::new();
        let ct2 = ct.clone();
        let token = new_token();
        let token2 = token.clone();
        let thread = std::thread::Builder::new().name("ferrite-mcp-http".into()).spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(rt) => rt,
                Err(e) => return eprintln!("ferrite-mcp http: {e}"),
            };
            let r = rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(std_listener)?;
                serve_http(server, listener, ct2, token2).await
            });
            if let Err(e) = r {
                eprintln!("ferrite-mcp http: {e}");
            }
            // A tool still running (or an approval nobody answered) must
            // not keep `stop` waiting.
            rt.shutdown_timeout(std::time::Duration::from_secs(2));
        })?;
        Ok(McpHttpServer { addr, token, ct, thread: Mutex::new(Some(thread)) })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The bearer token clients must send (`Authorization: Bearer <token>`).
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The URL MCP clients connect to.
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    pub fn stop(&self) {
        self.ct.cancel();
        if let Some(t) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = t.join();
        }
    }
}

impl Drop for McpHttpServer {
    fn drop(&mut self) {
        self.stop();
    }
}
