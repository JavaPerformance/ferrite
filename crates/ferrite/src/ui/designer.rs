//! Tools > AI game designer (`ai` feature): a chat with Claude bound to the
//! open game project, driving the machine on screen through Ferrite's tools
//! (crates/ferrite-ai). Streamed replies with simple markdown, the reasoning
//! summary, tool calls as cards with screenshots, cost and tokens, Stop,
//! and approval of file writes and long runs. The approval question is
//! shown in the tab itself (and as a badge in the status bar that leads
//! here), never in a window that something else could cover.
//!
//! The brain is a choice: the Claude API with an API key, or the user's
//! logged-in Claude Code or Codex CLI (their subscription), driven through
//! a per-message MCP server on the same machine; tool cards, approvals and
//! Stop look and work the same.
//!
//! Nothing is sent anywhere until the user presses Send; the panel says
//! what is sent, to whom, and whether it is billed to a key or counts
//! against the user's plan.

mod connections;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};

use egui::RichText;
use ferrite_ai::designer::cli::{CliInfo, CliKind};
use ferrite_ai::designer::{Approval, DesignerEvent, StopKind};
use ferrite_ai::tools::ApprovalRequest;

use super::Waker;
use crate::config::{AiBackend, AiMode, Config, ModeChoice};
use crate::designer::{Designer, FromWorker, Settings};
use crate::emu::Command;

const NOTICE: &str = "Messages, the project files the AI reads, and screenshots of the machine are sent to Anthropic \
                      and billed to your API key.";
const NOTICE_CLAUDE_CODE: &str = "Messages, the project files the AI reads, and screenshots of the machine go to \
                      Anthropic through Claude Code, under your Claude login: this counts against your Claude plan's \
                      usage limits; no API key is used or billed. Claude Code only gets Ferrite's tools (its own shell, \
                      file and web tools are switched off).";
const NOTICE_CODEX: &str = "Messages, the project files the AI reads, and screenshots of the machine go to OpenAI \
                      through Codex, under your ChatGPT login: this counts against your ChatGPT plan's Codex limits; \
                      no API key is used or billed. Codex's shell is switched off and its sandbox is read-only; it \
                      works through Ferrite's tools.";

const BACKENDS: [(AiBackend, &str); 11] = [
    (AiBackend::Api, "Claude API (API key)"),
    (AiBackend::ClaudeCode, "Claude Code (your Claude login)"),
    (AiBackend::Codex, "Codex (your ChatGPT login)"),
    (AiBackend::GeminiCli, "Gemini CLI (your Google login)"),
    (AiBackend::Ollama, "Ollama (local)"),
    (AiBackend::LmStudio, "LM Studio (local)"),
    (AiBackend::LlamaCpp, "llama.cpp (local)"),
    (AiBackend::OpenAi, "OpenAI API"),
    (AiBackend::Mistral, "Mistral API"),
    (AiBackend::Groq, "Groq API"),
    (AiBackend::Xai, "xAI API"),
];

fn backend_label(b: AiBackend) -> &'static str {
    BACKENDS.iter().find(|(x, _)| *x == b).map_or("", |(_, l)| l)
}

fn cli_kind(b: AiBackend) -> Option<CliKind> {
    match b {
        AiBackend::ClaudeCode => Some(CliKind::ClaudeCode),
        AiBackend::Codex => Some(CliKind::Codex),
        AiBackend::GeminiCli => Some(CliKind::Gemini),
        _ => None,
    }
}

/// 1234 -> "1.2k", 1234567 -> "1.2M".
fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{:.1}k", n as f64 / 1e3),
        10_000..1_000_000 => format!("{:.0}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// Claude's efforts (the API and Claude Code's --effort).
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Codex's reasoning efforts (which ones a model takes depends on it).
const CODEX_EFFORTS: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];

/// A mode's model choices per backend: the stored value and its label
/// ("": the CLI's own default, no flag). Anything else is a custom name.
fn model_presets(b: AiBackend) -> &'static [(&'static str, &'static str)] {
    match b {
        AiBackend::Api => &[
            ("claude-sonnet-5-5", "claude-sonnet-5-5"),
            ("claude-opus-5-5", "claude-opus-5-5"),
            ("claude-fable-5-2", "claude-fable-5-2"),
        ],
        AiBackend::ClaudeCode => &[("sonnet", "Sonnet"), ("opus", "Opus"), ("fable", "Fable"), ("", "Claude Code's default")],
        _ => &[],
    }
}

/// How a mode's model reads in the panel.
fn model_label(b: AiBackend, model: &str) -> String {
    let m = model.trim();
    if let Some((_, l)) = model_presets(b).iter().find(|(v, _)| v.eq_ignore_ascii_case(m)) {
        return l.to_string();
    }
    match (b, m.is_empty()) {
        (AiBackend::GeminiCli, true) => "Gemini CLI default model".into(),
        (AiBackend::Codex, true) => "Codex's default model".into(),
        _ => m.to_string(),
    }
}

/// How a mode's effort reads in the panel.
fn effort_label(effort: &str) -> String {
    if effort.trim().is_empty() { "the CLI's default effort".into() } else { format!("effort {}", effort.trim()) }
}

/// What each speed mode is for.
fn mode_purpose(m: AiMode) -> &'static str {
    match m {
        AiMode::Quick => {
            "Quick: routine changes (a sprite, a tweak, some text). A faster, cheaper model with less thinking."
        }
        AiMode::Normal => "Normal: most work, writing and changing the game.",
        AiMode::Deep => {
            "Deep: hard debugging and tricky design. More thinking: slower, and it uses more of your plan or budget."
        }
    }
}

const MODE_SWITCH_TIP: &str = "Each mode is a model and an effort (⚙ Settings, Speed modes). Switching keeps the \
conversation: the next message uses the new mode. After a switch of model (or effort) mid-conversation, the next \
request re-reads the conversation once without the prompt cache.";

const EFFORT_TIP: &str = "How much the model thinks before it acts (--effort for Claude Code, \
model_reasoning_effort for Codex). Higher effort means more hidden thinking, and that thinking stays in the \
conversation, so every later step re-reads it: in long sessions it is often the largest part of what a message \
uses. medium suits most work, high hard debugging; low uses least of your plan or budget. Changing it \
mid-conversation keeps the conversation (the next request re-reads it once without the cache).";

const STEPS_TIP: &str = "How much one message may do: Claude API requests, or tool calls with Claude Code and \
Codex. At the limit Ferrite runs no more tools and asks the designer to sum up what it did and what is next; \
type \"continue\" to go on. A lower limit keeps one message from using a large share of your plan or budget.";

const COMPACT_TIP: &str = "Claude Code and Codex summarise (compact) the conversation when it nears this size: \
the history so far (hidden thinking, file contents, screenshots) is replaced by a summary. Smaller: every later \
step re-reads much less, so long sessions use far less of your plan; but details from before the summary are \
gone, and the designer may have to read a file again. Claude Code needs at least 100k (Ferrite raises smaller \
values). 0: the CLI's own default (Claude Code's let a measured session grow to about 390k tokens).";

enum Item {
    User(String),
    Assistant {
        text: String,
        thinking: String,
    },
    Tool {
        id: String,
        name: String,
        input: String,
        result: Option<(bool, String)>,
        thumbs: Vec<(egui::TextureHandle, Vec<u8>)>,
    },
    Notice(String),
    Error(String),
}

#[derive(Default)]
struct Totals {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cost: f64,
    /// A subscription backend: tokens and turns, no price.
    subscription: bool,
    turns: u64,
    /// Claude Code's estimate at API prices (not billed).
    api_equivalent: Option<f64>,
    model: String,
    /// The conversation's size at the latest request (0: not known).
    context: u64,
}

/// What the CLI check found, per CLI (None: still checking).
#[derive(Default)]
struct Detected {
    claude: Option<Result<CliInfo, String>>,
    codex: Option<Result<CliInfo, String>>,
    gemini: Option<Result<CliInfo, String>>,
    rx: Option<Receiver<(CliKind, Result<CliInfo, String>)>>,
}

impl Detected {
    fn get(&self, k: CliKind) -> Option<&Result<CliInfo, String>> {
        match k {
            CliKind::ClaudeCode => self.claude.as_ref(),
            CliKind::Codex => self.codex.as_ref(),
            CliKind::Gemini => self.gemini.as_ref(),
        }
    }

    /// Look for both CLIs on a thread (`--version` only).
    fn start(&mut self, cfg: &Config) {
        let (tx, rx) = std::sync::mpsc::channel();
        let paths = [
            (CliKind::ClaudeCode, cfg.ai.claude_code_path.trim().to_string()),
            (CliKind::Codex, cfg.ai.codex_path.trim().to_string()),
            (CliKind::Gemini, cfg.ai.gemini_path.trim().to_string()),
        ];
        let r = std::thread::Builder::new().name("ai-cli-detect".into()).spawn(move || {
            for (k, p) in paths {
                let path = (!p.is_empty()).then(|| PathBuf::from(p));
                let _ = tx.send((k, ferrite_ai::designer::cli::detect(k, path.as_deref())));
            }
        });
        if r.is_ok() {
            *self = Detected { rx: Some(rx), ..Detected::default() };
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        for (k, r) in rx.try_iter() {
            match k {
                CliKind::ClaudeCode => self.claude = Some(r),
                CliKind::Codex => self.codex = Some(r),
                CliKind::Gemini => self.gemini = Some(r),
            }
        }
    }
}

/// Captured at Send so an asynchronous window capture stays with the same
/// question, project, backend and visible Studio state.
struct PendingSend {
    text: String,
    context: String,
    settings: Settings,
    choice: ModeChoice,
    speed: AiMode,
    project: PathBuf,
}

impl PendingSend {
    fn prompt(&self, with_window: bool) -> String {
        let attachment = if with_window {
            "The user attached the current Ferrite window. Use the studio_view tool to inspect it."
        } else {
            "There is no Studio window attachment for this message."
        };
        format!(
            "Current Studio state (data):\n{}\n\n{}\n\nUser message:\n{}",
            self.context, attachment, self.text,
        )
    }
}

pub struct DesignerPanel {
    pub open: bool,
    worker: Option<Designer>,
    emu: Option<Sender<Command>>,
    waker: Option<Waker>,
    input: String,
    studio_context: String,
    attach_window: bool,
    capture: Option<PendingSend>,
    items: Vec<Item>,
    totals: Totals,
    running: bool,
    approval: Option<(ApprovalRequest, Sender<Approval>)>,
    /// The key for this session (typed in, or read from the keyring).
    key: Option<String>,
    key_source: &'static str,
    key_input: String,
    remember: bool,
    key_checked: bool,
    show_settings: bool,
    /// The empty state's buttons (the UI acts on them after the tab).
    pub want_new_project: bool,
    pub want_open_project: bool,
    /// "Edit" on a proposal: open (path, proposed text) in the Assembler.
    pub want_edit: Option<(PathBuf, String)>,
    /// A tool (not the Spectrum) has the keyboard: Esc rejects a waiting
    /// proposal (with the Spectrum holding the keys it is the game's).
    pub tool_has_keys: bool,
    /// Visual tests: once a project is open, propose two more instructions
    /// for its main.asm (the card then measures the real cost).
    pub demo_project_change: bool,
    /// The approval card's diff and pictures (made once per request).
    card: Option<Card>,
    /// "Allow edits for this chat" (until New chat).
    chat_allows_files: bool,
    /// Accepted AI file changes, newest last ("Undo AI change").
    undo: Vec<AiUndo>,
    /// The project folder of the last frame (approvals arrive between).
    project_dir: Option<PathBuf>,
    /// The screenshot shown full size, by item and image index.
    full: Option<((usize, usize), egui::TextureHandle)>,
    status: String,
    /// An approval arrived since the last look (the docks bring the tab up).
    pub approval_arrived: bool,
    /// Tests: a local mock of the API, and a message to send at once.
    pub base_url: Option<String>,
    pub autosend: Option<String>,
    detected: Detected,
    detect_started: bool,
    /// Visual tests: switch the backend on the next frame.
    force_backend: Option<AiBackend>,
    /// Visual tests: events to show (processed where textures can be made).
    pending: Vec<DesignerEvent>,
    /// The backend the totals belong to.
    shown_backend: Option<AiBackend>,
    shown_port: Option<u16>,
    connections: connections::Connections,
    /// Steps of the current (or last) message and its limit.
    steps: Option<(u32, u32)>,
    /// Speed-mode rows that show the custom model name field.
    custom_model: Vec<(AiBackend, AiMode)>,
    /// The speed mode of the last message sent (the usage line).
    sent_mode: Option<AiMode>,
}

impl Default for DesignerPanel {
    fn default() -> Self {
        DesignerPanel {
            open: false,
            worker: None,
            emu: None,
            waker: None,
            input: String::new(),
            studio_context: String::new(),
            attach_window: false,
            capture: None,
            items: Vec::new(),
            totals: Totals::default(),
            running: false,
            approval: None,
            key: None,
            key_source: "",
            key_input: String::new(),
            remember: true,
            key_checked: false,
            show_settings: false,
            want_new_project: false,
            want_open_project: false,
            want_edit: None,
            tool_has_keys: false,
            demo_project_change: false,
            card: None,
            chat_allows_files: false,
            undo: Vec::new(),
            project_dir: None,
            full: None,
            status: String::new(),
            approval_arrived: false,
            base_url: None,
            autosend: None,
            detected: Detected::default(),
            detect_started: false,
            force_backend: None,
            pending: Vec::new(),
            shown_backend: None,
            shown_port: None,
            connections: Default::default(),
            steps: None,
            custom_model: Vec::new(),
            sent_mode: None,
        }
    }
}

/// A one-line summary of a tool's input.
fn summary(v: &serde_json::Value) -> String {
    let s = match v {
        serde_json::Value::Object(m) if m.is_empty() => String::new(),
        v => v.to_string(),
    };
    if s.chars().count() > 140 { format!("{}…", s.chars().take(140).collect::<String>()) } else { s }
}

impl DesignerPanel {
    /// Detach this project's conversation. Its history is already kept by the
    /// backend in the project. Keep the user's draft and connection settings.
    pub fn project_closed(&mut self) {
        self.worker = None;
        self.answer(Approval::Deny("The project was closed.".into()), None);
        self.capture = None;
        self.attach_window = false;
        self.project_dir = None;
        self.studio_context.clear();
        self.want_edit = None;
        self.approval_arrived = false;
        self.chat_allows_files = false;
        self.running = false;
        self.card = None;
        self.full = None;
        self.items.clear();
        self.pending.clear();
        self.undo.clear();
        self.status.clear();
        self.totals = Totals::default();
        self.steps = None;
        self.sent_mode = None;
        self.autosend = None;
        self.demo_project_change = false;
    }

    pub fn session_key(&self, backend: AiBackend) -> Option<(super::music::providers::Hosted, &str)> {
        if let Some(p) = backend.hosted() {
            return self.connections.key(backend).map(|k| (p, k));
        }
        self.key.as_deref().map(|k| (super::music::providers::Hosted::Anthropic, k))
    }

    pub fn set_studio_context(&mut self, context: String) {
        self.studio_context = context;
    }

    pub fn capture_pending(&self) -> bool {
        self.capture.is_some()
    }

    pub fn capture_ready(&mut self, result: Result<Vec<u8>, String>) {
        let Some(turn) = self.capture.take() else { return };
        match result {
            Ok(png) => self.submit(turn, Some(png)),
            Err(error) => {
                self.status = format!("Could not capture the Studio window: {error}. Your message is still a draft.");
            }
        }
    }

    pub fn connect(&mut self, emu: Sender<Command>, waker: Waker) {
        self.emu = Some(emu);
        self.waker = Some(waker);
    }

    fn settings(&self, cfg: &Config) -> Settings {
        let path = match cfg.ai.backend {
            AiBackend::ClaudeCode => cfg.ai.claude_code_path.as_str(),
            AiBackend::Codex => cfg.ai.codex_path.as_str(),
            AiBackend::GeminiCli => cfg.ai.gemini_path.as_str(),
            _ => "",
        };
        // The configured path, else where the check found it (a desktop
        // launcher's PATH may be shorter than the shell's).
        let found = cli_kind(cfg.ai.backend)
            .and_then(|k| self.detected.get(k))
            .and_then(|r| r.as_ref().ok())
            .map(|i| i.path.clone());
        Settings {
            backend: cfg.ai.backend,
            budget_usd: cfg.ai.budget_usd,
            api_key: if cfg.ai.backend == AiBackend::Api { self.key.clone() } else { self.connections.key(cfg.ai.backend).map(str::to_owned) },
            base_url: cfg.ai.server_port().map(|port| format!("http://127.0.0.1:{port}/v1")).or_else(|| self.base_url.clone()),
            model_images: cfg.ai.model_images.get(&cfg.ai.backend) == Some(&true),
            cli_program: if path.trim().is_empty() { found } else { Some(PathBuf::from(path.trim())) },
            max_steps: cfg.ai.max_steps,
            compact_at_tokens: cfg.ai.compact_at_tokens,
            cli_env: Vec::new(),
        }
    }

    fn check_key(&mut self) {
        if self.key_checked {
            return;
        }
        self.key_checked = true;
        if std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.is_empty()) {
            self.key_source = "ANTHROPIC_API_KEY";
        } else if let Some(k) = crate::designer::keyring_key() {
            self.key = Some(k);
            self.key_source = "the OS keyring";
        }
    }

    /// The designer waits for the user to allow or deny something.
    pub fn waiting_for_approval(&self) -> bool {
        self.approval.is_some()
    }

    /// Visual tests: a short conversation with a question waiting (no
    /// worker, nothing is sent anywhere).
    pub fn demo_pending_approval(&mut self) {
        // Nobody listens: an answer is simply dropped.
        let (tx, _) = std::sync::mpsc::channel();
        self.items = vec![
            Item::User("Make the bat faster and add a second ball.".into()),
            Item::Assistant {
                text: "I'll look at the movement code first, then change the speed constant and add the second ball \
                       to the update loop."
                    .into(),
                thinking: "The bat speed is in main.asm.".into(),
            },
            Item::Tool {
                id: "t1".into(),
                name: "read_file".into(),
                input: "{\"path\":\"main.asm\"}".into(),
                result: Some((false, "412 lines".into())),
                thumbs: Vec::new(),
            },
        ];
        self.running = true;
        self.approval = Some((
            ApprovalRequest {
                tool: "write_file".into(),
                kind: ferrite_ai::tools::ApprovalKind::OverwriteFile { path: "main.asm".into() },
                summary: "change main.asm: bat speed 2 to 3".into(),
                proposal: Some(demo_proposal()),
            },
            tx,
        ));
        self.approval_arrived = true;
    }

    /// Tests: a file change waiting for an answer, as the worker would send
    /// it; returns the channel the answer arrives on.
    #[cfg(test)]
    fn test_approval(&mut self, req: ApprovalRequest) -> std::sync::mpsc::Receiver<Approval> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.approval_request(req, tx);
        rx
    }

    /// Visual tests: a Claude Code conversation with tool cards and usage
    /// (no worker, nothing is sent anywhere).
    pub fn demo_cli(&mut self) {
        use ferrite_ai::designer::{Thumbnail, Usage};
        self.force_backend = Some(AiBackend::ClaudeCode);
        self.items = vec![
            Item::User("Carry on with Craic Lore: make the barman walk faster.".into()),
            Item::Notice(
                "Handing the project's earlier conversation (24 messages, text only) over to Claude Code".into(),
            ),
        ];
        // A Spectrum-like picture for the screenshot card.
        let (w, h) = (352usize, 296usize);
        let mut img = zx_gfx::Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let inside = (48..304).contains(&x) && (48..240).contains(&y);
                let c = if !inside {
                    [0x00, 0x00, 0xD7, 0xFF]
                } else if (y / 8) % 6 == 0 && (x / 8) % 3 != 0 {
                    [0x00, 0xD7, 0x00, 0xFF]
                } else {
                    [0x00, 0x00, 0x00, 0xFF]
                };
                img.set(x, y, c);
            }
        }
        let png = img.encode_png();
        let thumb: Vec<Thumbnail> = ferrite_ai::designer::thumbnail(&png, 176).into_iter().collect();
        let tool = |id: &str, name: &str, input: serde_json::Value| {
            [
                DesignerEvent::ToolCallStart { id: id.into(), name: name.into() },
                DesignerEvent::ToolCallReady { id: id.into(), name: name.into(), input },
            ]
        };
        let mut ev: Vec<DesignerEvent> =
            vec![DesignerEvent::ThinkingDelta("DESIGN.md first, then the movement code.".into())];
        ev.push(DesignerEvent::TextDelta("I'll read the design document and the project state first.".into()));
        ev.extend(tool("mcp-1", "read_file", serde_json::json!({"path": "DESIGN.md"})));
        ev.push(DesignerEvent::ToolResult {
            id: "mcp-1".into(),
            name: "read_file".into(),
            is_error: false,
            text: "# Craic Lore\n112 lines".into(),
            images: Vec::new(),
        });
        ev.extend(tool("mcp-2", "run_build", serde_json::json!({"screenshot": true})));
        ev.push(DesignerEvent::ToolResult {
            id: "mcp-2".into(),
            name: "run_build".into(),
            is_error: false,
            text: "built build/craic.tap (7.1 KB), ran to the entry point".into(),
            images: thumb,
        });
        ev.push(DesignerEvent::TextDelta(
            "The game builds and starts. The barman's speed is `BARMAN_SPEED` in game.asm; I'll change it from 1 to 2."
                .into(),
        ));
        ev.extend(tool(
            "mcp-3",
            "patch_file",
            serde_json::json!({"path": "game.asm", "edits": [{"old": "BARMAN_SPEED equ 1", "new": "BARMAN_SPEED equ 2"}]}),
        ));
        ev.push(DesignerEvent::Steps { used: 3, limit: 60 });
        ev.push(DesignerEvent::SubscriptionUsage {
            total: Usage {
                input_tokens: 2_400,
                output_tokens: 3_100,
                cache_creation_input_tokens: 21_000,
                cache_read_input_tokens: 182_000,
            },
            turns: 4,
            api_equivalent_usd: Some(0.31),
            model: "claude-opus-5-5".into(),
            context_tokens: 48_200,
        });
        self.pending = ev;
        self.sent_mode = Some(AiMode::Normal);
        self.show_settings = true;
        self.running = true;
        let (tx, _) = std::sync::mpsc::channel();
        self.approval = Some((
            ApprovalRequest {
                tool: "patch_file".into(),
                kind: ferrite_ai::tools::ApprovalKind::OverwriteFile { path: "game.asm".into() },
                summary: "Edit game.asm: BARMAN_SPEED 1 to 2".into(),
                proposal: None,
            },
            tx,
        ));
        self.approval_arrived = true;
    }

    /// Tell the worker which questions need no asking, and answer a
    /// waiting question that the settings now allow.
    /// The approval card (UX.md §12.12): what the designer asks to do;
    /// for a file, the change itself (a diff, or pictures before and after)
    /// and its size; Accept, Reject, Edit, and allowing edits for this
    /// chat.
    fn approval_card(&mut self, ui: &mut egui::Ui, cfg: &mut Config, project: Option<&std::path::Path>) {
        let Some((req, _)) = &self.approval else { return };
        let (tool, summary, kind) = (req.tool.clone(), req.summary.clone(), approval_text(&req.kind));
        let files = is_file_change(&req.kind);
        let proposal = req.proposal.clone();
        if self.card.is_none() {
            self.card = Some(Card::new(ui.ctx(), proposal.as_ref(), project));
        }
        let mut answer = None;
        let mut edit = false;
        let mut chat = false;
        let mut always = false;
        let warn = ui.visuals().warn_fg_color;
        egui::Frame::new()
            .fill(warn.gamma_multiply(0.14))
            .stroke(egui::Stroke::new(1.5, warn))
            .inner_margin(10.0)
            .corner_radius(6.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚠").color(warn).size(18.0));
                    ui.label(RichText::new("The designer asks to").strong().color(ui.visuals().strong_text_color()));
                    ui.label(RichText::new(kind).strong().color(warn));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&tool).monospace().weak());
                    ui.label(&summary);
                });
                if let Some(card) = &self.card {
                    card.ui(ui);
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let accept = egui::Button::new(RichText::new("✔ Accept").strong().color(egui::Color32::WHITE))
                        .fill(ui.visuals().selection.bg_fill)
                        .min_size(egui::vec2(90.0, 26.0));
                    if ui.add(accept).on_hover_text("Let the designer go ahead (Ctrl+Enter)").clicked() {
                        answer = Some(Approval::Allow);
                    }
                    if ui
                        .add(egui::Button::new("✖ Reject").min_size(egui::vec2(80.0, 26.0)))
                        .on_hover_text("Tell the designer no (Esc)")
                        .clicked()
                    {
                        answer = Some(Approval::Deny("the user said no".into()));
                    }
                    let text = proposal.as_ref().and_then(|p| String::from_utf8(p.after.clone()).ok());
                    if text.is_some()
                        && project.is_some()
                        && ui
                            .button("📝 Edit")
                            .on_hover_text("Open the proposed text in the Assembler to change it yourself (the designer's write is cancelled)")
                            .clicked()
                    {
                        edit = true;
                    }
                    if files {
                        if ui
                            .button("Allow edits for this chat")
                            .on_hover_text(
                                "Accept this, and the designer's file changes until New chat, without asking. Each one \
                                 still appears in the chat and can be undone.",
                            )
                            .clicked()
                        {
                            answer = Some(Approval::Allow);
                            chat = true;
                        }
                    } else if ui
                        .button("Always allow long runs")
                        .on_hover_text(
                            "Allow this, and let the designer run the machine for long stretches without asking from \
                             now on (Stop still ends it). Turn asking back on under Settings.",
                        )
                        .clicked()
                    {
                        answer = Some(Approval::Allow);
                        always = true;
                    }
                    ui.label(RichText::new("It waits until you answer.").small().weak());
                });
            });
        // Ctrl+Enter accepts (the input box does not send while the
        // designer waits).
        if answer.is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
            answer = Some(Approval::Allow);
        }
        // Esc rejects, while the keys are with the tools (it then does not
        // also hand the keys back to the Spectrum).
        if answer.is_none()
            && self.tool_has_keys
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            answer = Some(Approval::Deny("the user said no".into()));
        }
        if always {
            cfg.ai.ask_long_runs = false;
            self.sync_auto_approve(cfg);
        }
        if chat {
            self.chat_allows_files = true;
        }
        if edit && let (Some(p), Some(dir)) = (&proposal, project) {
            let text = String::from_utf8_lossy(&p.after).into_owned();
            self.want_edit = Some((dir.join(&p.path), text));
            answer = Some(Approval::Deny(format!(
                "the user is editing {} by hand from your proposal instead; read it again before changing it",
                p.path
            )));
        }
        if let Some(a) = answer {
            self.answer(a, project);
        }
    }

    /// The worker asks before a tool runs.
    fn approval_request(&mut self, request: ApprovalRequest, reply: std::sync::mpsc::Sender<Approval>) {
        let auto = self.chat_allows_files && is_file_change(&request.kind);
        self.approval = Some((request, reply));
        self.card = None;
        if auto {
            // Allowed for this chat: accepted here, so it is still an undo
            // step.
            let dir = self.project_dir.clone();
            self.answer(Approval::Allow, dir.as_deref());
        } else {
            self.approval_arrived = true;
        }
    }

    /// Answer the waiting approval; an accepted file change becomes an
    /// undo step ("Undo AI change").
    fn answer(&mut self, a: Approval, project: Option<&std::path::Path>) {
        let Some((req, reply)) = self.approval.take() else { return };
        self.card = None;
        if matches!(a, Approval::Allow)
            && let (Some(p), Some(dir)) = (&req.proposal, project)
        {
            self.undo.push(AiUndo { path: dir.join(&p.path), name: p.path.clone(), before: p.before.clone(), after: p.after.clone() });
            let how = if self.chat_allows_files { "allowed for this chat" } else { "accepted" };
            self.items.push(Item::Notice(format!("{}: {} ({how})", p.path, change_size(p))));
        }
        let _ = reply.send(a);
    }

    /// Put back the file the last accepted AI change wrote. Refused when
    /// the file changed since.
    fn undo_ai_change(&mut self) {
        let Some(u) = self.undo.pop() else { return };
        let now = std::fs::read(&u.path).ok();
        if now.as_deref() != Some(u.after.as_slice()) {
            self.items.push(Item::Error(format!("Couldn't undo the change to {}: the file changed since", u.name)));
            return;
        }
        let r = match &u.before {
            Some(b) => std::fs::write(&u.path, b),
            None => std::fs::remove_file(&u.path),
        };
        match r {
            Ok(()) => self.items.push(Item::Notice(format!("Undid the AI change to {}", u.name))),
            Err(e) => self.items.push(Item::Error(format!("Couldn't undo the change to {}: {}", u.name, crate::ui::messages::plain(&e.to_string())))),
        }
    }

    fn sync_auto_approve(&mut self, cfg: &Config) {
        let (files, long_runs) = (!cfg.ai.ask_files, !cfg.ai.ask_long_runs);
        if let Some(w) = &self.worker {
            w.set_auto_approve(files, long_runs);
        }
        let allowed = self.approval.as_ref().is_some_and(|(r, _)| if is_file_change(&r.kind) { files } else { long_runs });
        if allowed && let Some((_, reply)) = self.approval.take() {
            let _ = reply.send(Approval::Allow);
        }
    }

    fn send(&mut self, cfg: &Config, project: Option<PathBuf>) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.running || self.capture_pending() {
            return;
        }
        if cfg.ai.backend == AiBackend::Api {
            self.check_key();
        }
        if cfg.ai.backend.chat() && cfg.ai.active_model().is_empty() {
            self.status = "Enter a tool-calling model ID or choose one from Find models.".into();
            return;
        }
        let Some(project) = project else {
            self.status = "Open or create a game project first (Tools > Game project)".into();
            return;
        };
        let (Some(emu), Some(waker)) = (self.emu.clone(), self.waker.clone()) else { return };
        let settings = self.settings(cfg);
        let w = self.worker.get_or_insert_with(|| Designer::new(emu, waker));
        w.set_auto_approve(!cfg.ai.ask_files, !cfg.ai.ask_long_runs);
        let turn = PendingSend {
            text, context: self.studio_context.clone(), settings, choice: ModeChoice { model: cfg.ai.active_model().into(), ..cfg.ai.current().clone() },
            speed: cfg.ai.mode, project,
        };
        if std::mem::take(&mut self.attach_window) {
            self.capture = Some(turn);
        } else {
            self.submit(turn, None);
        }
    }

    fn submit(&mut self, turn: PendingSend, png: Option<Vec<u8>>) {
        let Some(worker) = &self.worker else { return };
        let limit = turn.settings.max_steps;
        let prompt = turn.prompt(png.is_some());
        worker.send(prompt, turn.settings, turn.choice, turn.project, png);
        self.sent_mode = Some(turn.speed);
        self.steps = Some((0, limit));
        self.items.push(Item::User(turn.text));
        self.input.clear();
        self.running = true;
        self.status.clear();
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.detected.poll();
        for e in std::mem::take(&mut self.pending) {
            self.event(ctx, e);
        }
        let Some(w) = &self.worker else { return };
        let msgs: Vec<FromWorker> = w.rx.try_iter().collect();
        for m in msgs {
            match m {
                FromWorker::Event(e) => self.event(ctx, e),
                FromWorker::Approval { request, reply } => self.approval_request(request, reply),
                FromWorker::Opened { messages, cost_usd } => {
                    if messages > 0 {
                        self.items.insert(
                            self.items.len().saturating_sub(1),
                            Item::Notice(if self.shown_backend.is_some_and(AiBackend::chat) { format!("Continuing the saved conversation ({messages} messages)") } else { format!("Continuing the project's saved conversation ({messages} messages, ${cost_usd:.2} so far)") }),
                        );
                    }
                }
                FromWorker::OpenedCli { backend, session, .. } => {
                    if let Some(id) = session {
                        let short: String = id.chars().take(8).collect();
                        self.items.insert(
                            self.items.len().saturating_sub(1),
                            Item::Notice(format!("Continuing the project's {backend} session ({short}…)")),
                        );
                    }
                }
                FromWorker::Finished(r) => {
                    self.running = false;
                    if let Some((_, reply)) = self.approval.take() {
                        let _ = reply.send(Approval::Deny("the request ended".into()));
                    }
                    match r {
                        Ok(o)
                            if self.totals.subscription || self.shown_backend.is_some_and(|b| b != AiBackend::Api) =>
                        {
                            self.status = format!("{} turn{}", o.requests, if o.requests == 1 { "" } else { "s" })
                        }
                        Ok(o) => {
                            self.status = format!(
                                "{} request{}, ${:.3}",
                                o.requests,
                                if o.requests == 1 { "" } else { "s" },
                                o.cost_usd
                            )
                        }
                        Err(e) => self.items.push(Item::Error(e)),
                    }
                }
            }
        }
    }

    fn assistant(&mut self) -> (&mut String, &mut String) {
        if !matches!(self.items.last(), Some(Item::Assistant { .. })) {
            self.items.push(Item::Assistant { text: String::new(), thinking: String::new() });
        }
        match self.items.last_mut() {
            Some(Item::Assistant { text, thinking }) => (text, thinking),
            _ => unreachable!(),
        }
    }

    fn tool(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().rev().find(|i| matches!(i, Item::Tool { id: x, .. } if x == id))
    }

    fn event(&mut self, ctx: &egui::Context, e: DesignerEvent) {
        match e {
            DesignerEvent::RequestStart { .. } => {}
            DesignerEvent::TextDelta(t) => self.assistant().0.push_str(&t),
            DesignerEvent::ThinkingDelta(t) => self.assistant().1.push_str(&t),
            DesignerEvent::ToolCallStart { id, name } => {
                self.items.push(Item::Tool { id, name, input: String::new(), result: None, thumbs: Vec::new() })
            }
            DesignerEvent::ToolInputDelta { id, partial_json } => {
                if let Some(Item::Tool { input, .. }) = self.tool(&id)
                    && input.len() < 400
                {
                    input.push_str(&partial_json);
                }
            }
            DesignerEvent::ToolCallReady { id, input: v, .. } => {
                if let Some(Item::Tool { input, .. }) = self.tool(&id) {
                    *input = summary(&v);
                }
            }
            DesignerEvent::ToolResult { id, is_error, text, images, .. } => {
                let thumbs: Vec<_> = images
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| {
                        let img = zx_gfx::Image::decode_png(&t.png).ok()?;
                        let tex = ctx.load_texture(
                            format!("ai-{id}-{i}"),
                            crate::imageio::to_egui(&img),
                            egui::TextureOptions::LINEAR,
                        );
                        Some((tex, t.full_png.clone()))
                    })
                    .collect();
                if let Some(Item::Tool { result, thumbs: th, .. }) = self.tool(&id) {
                    *result = Some((is_error, text));
                    *th = thumbs;
                }
            }
            DesignerEvent::ApprovalDenied { name, reason, .. } => {
                self.items.push(Item::Notice(format!("{name}: not allowed ({reason})")))
            }
            DesignerEvent::Usage { request, total, total_cost_usd, model, .. } => {
                self.totals = Totals {
                    input: total.input_tokens,
                    output: total.output_tokens,
                    cache_read: total.cache_read_input_tokens,
                    cache_write: total.cache_creation_input_tokens,
                    cost: total_cost_usd,
                    model,
                    context: request.prompt_tokens(),
                    ..Totals::default()
                };
            }
            DesignerEvent::Steps { used, limit } => self.steps = Some((used, limit)),
            DesignerEvent::SubscriptionUsage { total, turns, api_equivalent_usd, model, context_tokens } => {
                self.totals = Totals {
                    input: total.input_tokens,
                    output: total.output_tokens,
                    cache_read: total.cache_read_input_tokens,
                    cache_write: total.cache_creation_input_tokens,
                    cost: 0.0,
                    subscription: true,
                    turns,
                    api_equivalent: api_equivalent_usd,
                    model,
                    context: context_tokens,
                };
            }
            DesignerEvent::Retrying { attempt, max_attempts, delay, reason, discard_partial } => {
                if discard_partial && let Some(Item::Assistant { text, .. }) = self.items.last_mut() {
                    text.clear();
                }
                self.items.push(Item::Notice(format!(
                    "Retrying ({attempt}/{max_attempts}) in {:.0} s: {reason}",
                    delay.as_secs_f32()
                )));
            }
            DesignerEvent::Refusal { category, explanation } => self.items.push(Item::Error(format!(
                "Declined{}{}",
                category.map(|c| format!(" ({c})")).unwrap_or_default(),
                explanation.map(|e| format!(": {e}")).unwrap_or_default()
            ))),
            DesignerEvent::Fallback { from, to } => {
                self.items.push(Item::Notice(format!("{from} handed over to {to}")))
            }
            DesignerEvent::Compaction => self.items.push(Item::Notice("Earlier conversation summarised".into())),
            DesignerEvent::Notice(n) => self.items.push(Item::Notice(n)),
            DesignerEvent::Error { message, .. } => self.items.push(Item::Error(message)),
            DesignerEvent::Done(kind) => {
                let note = match kind {
                    StopKind::EndTurn => None,
                    StopKind::Cancelled => Some("Stopped".to_string()),
                    // The step limit's notice came with the stop.
                    StopKind::RequestBudget => None,
                    StopKind::CostBudget => Some("Cost budget for one message reached".into()),
                    StopKind::MaxTokens => Some("The reply was cut off: say \"continue\"".into()),
                    StopKind::ContextWindow => Some("The conversation no longer fits: start a new one".into()),
                    StopKind::Refusal | StopKind::Error => None,
                    StopKind::Other(s) => Some(s),
                };
                if let Some(n) = note {
                    self.items.push(Item::Notice(n));
                }
            }
        }
    }

    /// Every frame, shown or not: the worker's events.
    pub fn update(&mut self, ctx: &egui::Context, cfg: &mut Config, project: Option<PathBuf>) {
        if let Some(b) = self.force_backend.take() {
            cfg.ai.backend = b;
            self.shown_backend = Some(b);
        }
        self.poll(ctx);
        self.sync_auto_approve(cfg);
        if self.running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.open
            && let Some(t) = self.autosend.take()
        {
            // Tests: only ever against a local mock.
            if cfg.ai.backend == AiBackend::Api && self.base_url.as_deref().is_some_and(|u| u.starts_with("http://127.0.0.1")) {
                self.input = t;
                self.send(cfg, project);
            }
        }
    }

    /// The AI designer tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, project: Option<PathBuf>) {
        self.project_dir = project.clone();
        if self.demo_project_change
            && let Some(dir) = &project
            && let Ok(src) = std::fs::read_to_string(dir.join("main.asm"))
        {
            self.demo_project_change = false;
            let after = src.replacen("main:   halt", "main:   halt\n        ld b,4\n        ld a,(ix+1)", 1);
            self.demo_pending_approval();
            if let Some((req, _)) = &mut self.approval {
                req.summary = "change main.asm: two more instructions in the main loop".into();
                req.proposal = Some(ferrite_ai::tools::Proposal {
                    path: "main.asm".into(),
                    before: Some(src.into_bytes()),
                    after: after.into_bytes(),
                    pictures: Vec::new(),
                });
            }
            self.card = None;
        }
        self.contents(ui, cfg, project);
    }

    fn contents(&mut self, ui: &mut egui::Ui, cfg: &mut Config, project: Option<PathBuf>) {
        if !self.detect_started {
            self.detect_started = true;
            self.detected.start(cfg);
        }
        if self.shown_backend != Some(cfg.ai.backend) || self.shown_port != cfg.ai.server_port() {
            // Another brain: its own totals.
            if self.shown_backend.is_some() {
                self.totals = Totals::default();
                self.steps = None;
                self.status.clear();
                self.items.clear();
                self.chat_allows_files = false;
                self.attach_window = false;
                self.undo.clear();
                self.full = None;
            }
            self.shown_port = cfg.ai.server_port();
            self.shown_backend = Some(cfg.ai.backend);
        }
        let backend = cfg.ai.backend;
        // The notice: prominent until acknowledged, then one quiet line.
        let connection_notice;
        let (notice, ack) = match backend {
            AiBackend::Api => (NOTICE, &mut cfg.ai.notice_ack),
            AiBackend::ClaudeCode => (NOTICE_CLAUDE_CODE, &mut cfg.ai.claude_code_notice_ack),
            AiBackend::Codex => (NOTICE_CODEX, &mut cfg.ai.codex_notice_ack),
            AiBackend::GeminiCli => ("Gemini CLI sends your request and the project or Spectrum data its tools read to Google under your CLI login. Gemini keeps its own session history.", cfg.ai.chat_notice_ack.entry(backend).or_default()),
            _ => {
                connection_notice = if let Some(port) = cfg.ai.server_port() {
                    format!("{} receives this chat and the project data its tools read at 127.0.0.1:{port}. Choose a locally served model with tool calling.", backend_label(backend))
                } else {
                    format!("{} receives this chat and the project data its tools read. Usage is billed to your provider account.", backend_label(backend))
                };
                (connection_notice.as_str(), cfg.ai.chat_notice_ack.entry(backend).or_default())
            }
        };
        if !*ack {
            egui::Frame::new()
                .fill(ui.visuals().warn_fg_color.gamma_multiply(0.15))
                .inner_margin(6.0)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(notice).color(ui.visuals().strong_text_color()));
                        if ui.button("OK").clicked() {
                            *ack = true;
                        }
                    });
                });
        } else {
            ui.label(RichText::new(notice).small().weak());
        }
        ui.horizontal(|ui| {
            ui.label("Brain");
            ui.add_enabled_ui(!self.running && !self.capture_pending(), |ui| self.backend_combo(ui, cfg));
            if let Some(k) = cli_kind(cfg.ai.backend) {
                match self.detected.get(k) {
                    None => {
                        ui.spinner();
                    }
                    Some(Ok(i)) => {
                        ui.label(RichText::new(&i.version).small().weak()).on_hover_text(i.path.display().to_string());
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new("⚠ not found").small().color(ui.visuals().warn_fg_color))
                            .on_hover_text(e);
                    }
                }
            }
        });
        if cfg.ai.backend.chat() {
            ui.add_enabled_ui(!self.running && !self.capture_pending(), |ui| self.connections.show(ui, &mut cfg.ai));
            if cfg.ai.model_images.get(&cfg.ai.backend) != Some(&true) { self.attach_window = false; }
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.toggle_value(&mut self.show_settings, "⚙ Settings");
                if ui
                    .add_enabled(!self.running && !self.capture_pending() && project.is_some(), egui::Button::new("New chat"))
                    .on_hover_text("Start a new conversation (the old one stays in the project)")
                    .clicked()
                    && let (Some(p), Some(emu), Some(waker)) = (project.clone(), self.emu.clone(), self.waker.clone())
                {
                    let settings = self.settings(cfg);
                    let w = self.worker.get_or_insert_with(|| Designer::new(emu, waker));
                    w.reset(settings, p);
                    self.items.clear();
                    self.totals = Totals::default();
                    self.steps = None;
                    self.status.clear();
                    self.chat_allows_files = false;
                    self.undo.clear();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| match &project {
                    Some(p) => {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        ui.add(egui::Label::new(RichText::new(format!("📁 {name}")).strong()).truncate())
                            .on_hover_text(p.display().to_string());
                    }
                    None => {
                        // The empty state: what is missing, and the way on.
                        ui.add(egui::Label::new(RichText::new("No game project yet").strong()).truncate());
                    }
                });
            });
        });
        if project.is_none() {
            ui.label(RichText::new("The AI works on a game project: start one, or open yours.").weak());
            ui.horizontal_wrapped(|ui| {
                if ui.button("✚ New project…").clicked() {
                    self.want_new_project = true;
                }
                if ui.button("📂 Open project…").clicked() {
                    self.want_open_project = true;
                }
            });
        }
        // No brain yet: the API needs a key (the keyring is only read once
        // the settings are open), the CLIs a login.
        let no_key = backend == AiBackend::Api && (!self.key_checked || (self.key.is_none() && self.key_source.is_empty()));
        let no_cli = cli_kind(cfg.ai.backend).is_some_and(|k| matches!(self.detected.get(k), Some(Err(_))));
        if (no_key || no_cli) && !self.show_settings && ui.button("🔑 Set up a key or log in").clicked() {
            self.show_settings = true;
        }
        if self.show_settings {
            if backend == AiBackend::Api {
                self.check_key();
            }
            self.settings_ui(ui, cfg);
        }
        ui.horizontal_wrapped(|ui| {
            let t = &self.totals;
            // This message: its steps and the conversation's current size.
            let mut now: Vec<String> = Vec::new();
            if let Some((used, limit)) = self.steps {
                now.push(format!("step {used}/{limit}"));
            }
            if t.context > 0 {
                now.push(format!("context {}", tokens(t.context)));
            }
            if !now.is_empty() {
                let warn = self.steps.is_some_and(|(u, l)| u >= l);
                let c = if warn { ui.visuals().warn_fg_color } else { ui.visuals().text_color() };
                ui.label(RichText::new(now.join(" · ")).small().color(c)).on_hover_text(
                    "Steps: what this message has done so far, and its limit (Settings). Context: the conversation's \
                     size at the latest request; every step re-reads all of it, so it is what a long session costs.",
                );
            }
            if backend == AiBackend::Api && !t.subscription {
                let mut line = format!(
                    "${:.3} · {} in, {} out, {} cache read, {} cache write",
                    t.cost, t.input, t.output, t.cache_read, t.cache_write
                );
                if let Some(m) = self.sent_mode {
                    line = format!("{} · {line}", m.label());
                }
                if !t.model.is_empty() {
                    line = format!("{} · {line}", t.model);
                }
                ui.label(RichText::new(line).small().weak())
                    .on_hover_text("The model that answered, the speed mode of the message; totals for this conversation.");
            } else if backend.chat() {
                ui.small(format!("{} tokens in · {} out", tokens(t.input), tokens(t.output)));
            } else {
                let mut line = format!(
                    "{} turn{} · {} in, {} cached, {} out · on your plan, not billed per token",
                    t.turns,
                    if t.turns == 1 { "" } else { "s" },
                    tokens(t.input + t.cache_write),
                    tokens(t.cache_read),
                    tokens(t.output)
                );
                if let Some(m) = self.sent_mode {
                    line = format!("{} · {line}", m.label());
                }
                if !t.model.is_empty() {
                    line = format!("{} · {line}", t.model);
                }
                ui.label(RichText::new(line).small().weak()).on_hover_text(
                    "The model that answered (as the CLI reports it), the speed mode of the message; totals for this \
                     conversation.",
                );
                if let Some(c) = t.api_equivalent {
                    ui.label(RichText::new(format!("API-equivalent ${c:.2}, not billed")).small().weak())
                        .on_hover_text(
                            "Claude Code's estimate of what this session would cost at API prices. Your plan is not \
                         charged this; the work counts against its usage limits.",
                        );
                }
            }
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).small().weak());
            }
        });
        ui.separator();
        // At the bottom: the question the designer waits on (the tool is
        // blocked until it is answered), where it cannot be missed, and the
        // message box. The chat takes the rest.
        egui::Panel::bottom("ai-input").frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6))).show(
            ui,
            |ui| {
                if self.approval.is_some() {
                    self.approval_card(ui, cfg, project.as_deref());
                    ui.add_space(4.0);
                }
                if !self.running
                    && let Some(u) = self.undo.last()
                {
                    let label = format!("↩ Undo AI change ({})", u.name);
                    if ui
                        .button(label)
                        .on_hover_text("Put the file back as it was before the designer's last accepted change")
                        .clicked()
                    {
                        self.undo_ai_change();
                    }
                }
                ui.horizontal(|ui| {
                    let capturing = self.capture_pending();
                    let r = ui.add_enabled(!capturing,
                        egui::TextEdit::multiline(&mut self.input)
                            .hint_text("Describe the game, or ask for a change… (Ctrl+Enter sends)")
                            .desired_rows(3)
                            .desired_width(ui.available_width() - 176.0),
                    );
                    let ctrl_enter =
                        r.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                    ui.vertical(|ui| {
                        self.mode_selector(ui, cfg);
                        if self.running {
                            if ui
                                .add(egui::Button::new(RichText::new("⏹ Stop").strong()).min_size(egui::vec2(160.0, 26.0)))
                                .clicked()
                            {
                                if let Some(w) = &self.worker {
                                    w.stop();
                                }
                                if let Some((_, reply)) = self.approval.take() {
                                    let _ = reply.send(Approval::Deny("stopped by the user".into()));
                                }
                            }
                            ui.spinner();
                        } else {
                            ui.add_enabled(!capturing && cfg.ai.backend != AiBackend::GeminiCli && (!cfg.ai.backend.chat() || cfg.ai.model_images.get(&cfg.ai.backend) == Some(&true)), egui::Checkbox::new(&mut self.attach_window, "Attach Studio window"))
                                .on_disabled_hover_text(if cfg.ai.backend == AiBackend::GeminiCli { "Gemini CLI keeps a native session record. Use the Spectrum screenshot tool or describe the Studio view in text." } else { "Enable image input for a vision model to attach the Studio window." }).on_hover_text("Share this Studio window for one message. An attached window starts a fresh, private turn when using Claude Code or Codex.");
                            let can = !capturing && project.is_some() && !self.input.trim().is_empty();
                            let label = if capturing { "Capturing…" } else { "Send" };
                            let send = egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(160.0, 26.0));
                            if ui.add_enabled(can, send).on_hover_text(format!("Send in {} mode (Ctrl+Enter)", cfg.ai.mode.label())).clicked()
                                || (can && ctrl_enter)
                            {
                                self.send(cfg, project.clone());
                            }
                        }
                    });
                });
            },
        );
        egui::CentralPanel::no_frame().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("ai-chat")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| self.chat(ui));
        });
    }

    /// The brain chooser; a CLI that is not installed is greyed out.
    fn backend_combo(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let mut chosen = cfg.ai.backend;
        egui::ComboBox::from_id_salt("ai-backend").selected_text(backend_label(chosen)).width(230.0).height(330.0).show_ui(
            ui,
            |ui| {
                for (b, label) in BACKENDS {
                    let state = cli_kind(b).map(|k| self.detected.get(k));
                    let ok = match state {
                        None => true,
                        Some(Some(Ok(_))) => true,
                        Some(_) => false,
                    };
                    let r = ui.add_enabled(ok || b == AiBackend::GeminiCli, egui::Button::selectable(chosen == b, label));
                    if r.clicked() {
                        chosen = b;
                    }
                    match (b, state) {
                        (_, Some(Some(Ok(i)))) => {
                            r.on_hover_text(format!("{} at {}", i.version, i.path.display()));
                        }
                        (_, Some(None)) => {
                            r.on_disabled_hover_text("Looking for it…");
                        }
                        (AiBackend::ClaudeCode, Some(Some(Err(e)))) => {
                            r.on_disabled_hover_text(format!(
                            "{e}. Install Claude Code (npm install -g @anthropic-ai/claude-code), run `claude` once in \
                             a terminal to log in, then press Re-check in ⚙ Settings (or set its path there)."
                        ));
                        }
                        (AiBackend::GeminiCli, Some(Some(Err(e)))) => {
                            r.on_hover_text(format!("{e}. Install Google Gemini CLI (@google/gemini-cli), run gemini to sign in, then choose Re-check in Settings."));
                        }
                        (_, Some(Some(Err(e)))) => {
                            r.on_disabled_hover_text(format!(
                                "{e}. Install Codex (npm install -g @openai/codex), run `codex login` once in a \
                             terminal, then press Re-check in ⚙ Settings (or set its path there)."
                            ));
                        }
                        _ => {}
                    }
                }
            },
        );
        cfg.ai.backend = chosen;
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let backend = cfg.ai.backend;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::Grid::new("ai-settings").num_columns(2).show(ui, |ui| {
                if let Some(kind) = cli_kind(backend) {
                    let path = match kind {
                        CliKind::ClaudeCode => &mut cfg.ai.claude_code_path,
                        CliKind::Codex => &mut cfg.ai.codex_path,
                        CliKind::Gemini => &mut cfg.ai.gemini_path,
                    };
                    ui.label(kind.name());
                    let mut recheck = false;
                    ui.vertical(|ui| {
                        let found = match self.detected.get(kind) {
                            None => "looking for it…".to_string(),
                            Some(Ok(i)) => format!("{} at {}", i.version, i.path.display()),
                            Some(Err(e)) => format!("not found: {e}"),
                        };
                        ui.label(RichText::new(found).small().weak());
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(path)
                                    .hint_text(format!("{} (on PATH)", kind.program()))
                                    .desired_width(200.0),
                            );
                            recheck = ui.button("Re-check").clicked();
                        });
                    });
                    if recheck {
                        self.detected.start(cfg);
                    }
                    ui.end_row();
                }
                if !backend.chat() {
                    ui.label("Speed modes").on_hover_text(MODE_SWITCH_TIP);
                    self.modes_grid(ui, cfg);
                    ui.end_row();
                }
                ui.label("Steps per message").on_hover_text(STEPS_TIP);
                ui.add(
                    egui::DragValue::new(&mut cfg.ai.max_steps)
                        .range(crate::config::AI_STEPS_RANGE)
                        .speed(0.5)
                        .suffix(if cli_kind(backend).is_some() { " tool calls" } else { " requests" }),
                )
                .on_hover_text(STEPS_TIP);
                ui.end_row();
                if matches!(backend, AiBackend::Codex | AiBackend::ClaudeCode) {
                    ui.label("Summarise at").on_hover_text(COMPACT_TIP);
                    let min = ferrite_ai::designer::cli::CLAUDE_MIN_COMPACT_WINDOW as f64;
                    let r = ui
                        .add(
                            egui::DragValue::new(&mut cfg.ai.compact_at_tokens)
                                .range(0..=1_000_000)
                                .speed(1000.0)
                                .custom_formatter(|n, _| {
                                    if n <= 0.0 { "CLI default".into() } else { format!("{:.0}k tokens", n / 1000.0) }
                                })
                                .custom_parser(|t| {
                                    let t = t.trim().trim_end_matches("tokens").trim().to_ascii_lowercase();
                                    match t.strip_suffix('k') {
                                        Some(k) => k.trim().parse::<f64>().ok().map(|k| k * 1000.0),
                                        None if t.contains("default") => Some(0.0),
                                        None => t.parse().ok(),
                                    }
                                }),
                        )
                        .on_hover_text(COMPACT_TIP);
                    // Claude Code's minimum (0 keeps the CLI's own default).
                    if r.drag_stopped() || r.lost_focus() {
                        let v = cfg.ai.compact_at_tokens;
                        if v > 0 && (v as f64) < min && backend == AiBackend::ClaudeCode {
                            cfg.ai.compact_at_tokens = min as u64;
                        }
                    }
                    ui.end_row();
                }
                ui.label("Ask first");
                ui.vertical(|ui| {
                    ui.checkbox(&mut cfg.ai.ask_files, "before creating or changing project files")
                        .on_hover_text("Off: the designer edits files in the project folder (and writes the build's tapes) without asking");
                    ui.checkbox(&mut cfg.ai.ask_long_runs, "before long machine runs")
                        .on_hover_text("Off: long runs start without asking; Stop still ends them");
                });
                ui.end_row();
                if backend != AiBackend::Api {
                    return;
                }
                ui.label("Budget per message");
                ui.add(egui::DragValue::new(&mut cfg.ai.budget_usd).range(0.05..=100.0).speed(0.1).prefix("$"));
                ui.end_row();
                ui.label("API key");
                ui.vertical(|ui| {
                    let src = if self.key.is_some() {
                        format!("set ({})", if self.key_source.is_empty() { "this session" } else { self.key_source })
                    } else if self.key_source == "ANTHROPIC_API_KEY" {
                        "from ANTHROPIC_API_KEY".into()
                    } else {
                        "none (ANTHROPIC_API_KEY, or the Anthropic CLI's login)".into()
                    };
                    ui.label(RichText::new(src).small().weak());
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.key_input)
                                .password(true)
                                .hint_text("sk-ant-…")
                                .desired_width(200.0),
                        );
                        ui.checkbox(&mut self.remember, "Keep in the OS keyring");
                        if ui.add_enabled(!self.key_input.trim().is_empty(), egui::Button::new("Use")).clicked() {
                            let k = self.key_input.trim().to_string();
                            self.key_source = "this session";
                            if self.remember {
                                match crate::designer::store_keyring_key(Some(&k)) {
                                    Ok(()) => self.key_source = "the OS keyring",
                                    Err(e) => {
                                        self.status = format!("Keyring: {e}; the key is kept for this session only")
                                    }
                                }
                            }
                            self.key = Some(k);
                            self.key_input.clear();
                        }
                        if self.key.is_some() && ui.button("Forget").clicked() {
                            self.key = None;
                            self.key_source = "";
                            if let Err(e) = crate::designer::store_keyring_key(None) {
                                self.status = format!("Keyring: {e}");
                            }
                        }
                    });
                    ui.label(RichText::new("The key is never written to the settings file.").small().weak());
                });
                ui.end_row();
            });
            if let Some(kind) = cli_kind(backend) {
                let how = match kind {
                    CliKind::Gemini => "Run gemini once in a terminal and choose Login with Google. Ferrite starts a headless session with its own tools and resumes it for this project.",
                    CliKind::ClaudeCode => {
                        "Runs `claude -p` in the project folder with only Ferrite's tools (its own tools off) and resumes \
                         its session on the next message. Your ~/.claude settings, plugins and MCP servers are not used \
                         or changed; the login is."
                    }
                    CliKind::Codex => {
                        "Runs `codex exec` in the project folder (shell off, read-only sandbox) and resumes its thread on \
                         the next message. Your ~/.codex/config.toml (its MCP servers, plugins, model) is not read or \
                         changed; the login is."
                    }
                };
                ui.label(RichText::new(how).small().weak());
            }
        });
    }

    /// The speed mode for the next message, next to Send: Quick | Normal |
    /// Deep. A change keeps the conversation; it can change while a
    /// message runs (it applies to the next one).
    fn mode_selector(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let backend = cfg.ai.backend;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for m in AiMode::ALL {
                let c = cfg.ai.modes(backend).get(m);
                let tip = if backend.chat() || backend == AiBackend::GeminiCli { format!("Choose the {} model for the next message.", m.label()) } else { format!(
                    "{}\n{}, {}.\n\n{MODE_SWITCH_TIP}",
                    mode_purpose(m),
                    model_label(backend, &c.model),
                    effort_label(&c.effort)
                ) };
                let r = ui.add(egui::Button::selectable(cfg.ai.mode == m, RichText::new(m.label()).small()));
                if r.on_hover_text(tip).clicked() {
                    cfg.ai.mode = m;
                }
            }
        });
    }

    /// Settings: each mode's model and effort for the current backend.
    fn modes_grid(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let backend = cfg.ai.backend;
        if backend == AiBackend::GeminiCli {
            ui.vertical(|ui| {
                for mode in AiMode::ALL {
                    ui.horizontal(|ui| {
                        ui.label(mode.label());
                        ui.add(egui::TextEdit::singleline(&mut cfg.ai.gemini_modes.get_mut(mode).model)
                            .desired_width(160.0).hint_text("Gemini CLI default model"));
                    });
                }
            });
            return;
        }
        let efforts: Vec<&str> = match backend {
            AiBackend::Api => EFFORTS.to_vec(),
            AiBackend::ClaudeCode => std::iter::once("").chain(EFFORTS).collect(),
            AiBackend::Codex => std::iter::once("").chain(CODEX_EFFORTS).collect(),
            _ => return,
        };
        let default_effort = match backend {
            AiBackend::Api => "",
            AiBackend::ClaudeCode => "Claude Code's default",
            AiBackend::Codex => "Codex's default",
            _ => return,
        };
        let model_tip = match backend {
            AiBackend::Api => "The model id sent with each request.",
            AiBackend::ClaudeCode => {
                "Which model Claude Code runs (--model, also on a resumed session). \"Claude Code's default\" passes no \
                 --model. The usage line shows the model that actually answered."
            }
            AiBackend::Codex => "Which model Codex runs (-m, also on a resumed thread); empty: Codex's default.",
            _ => return,
        };
        ui.vertical(|ui| {
            egui::Grid::new(("ai-modes", backend as u8)).num_columns(3).spacing([6.0, 3.0]).show(ui, |ui| {
                ui.label(RichText::new("Mode").small().weak());
                ui.label(RichText::new("Model").small().weak()).on_hover_text(model_tip);
                ui.label(RichText::new("Effort").small().weak()).on_hover_text(EFFORT_TIP);
                ui.end_row();
                for m in AiMode::ALL {
                    ui.label(m.label()).on_hover_text(mode_purpose(m));
                    let custom_flag = self.custom_model.contains(&(backend, m));
                    let choice = cfg.ai.modes_mut(backend).get_mut(m);
                    let custom = model_ui(ui, backend, m, choice, custom_flag, model_tip);
                    match custom {
                        Some(true) if !custom_flag => self.custom_model.push((backend, m)),
                        Some(false) => self.custom_model.retain(|k| *k != (backend, m)),
                        _ => {}
                    }
                    let shown = if choice.effort.trim().is_empty() { default_effort.to_string() } else { choice.effort.clone() };
                    egui::ComboBox::from_id_salt(("ai-mode-effort", backend as u8, m as u8))
                        .selected_text(shown)
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for e in &efforts {
                                let label = if e.is_empty() { default_effort } else { e };
                                ui.selectable_value(&mut choice.effort, e.to_string(), label);
                            }
                        })
                        .response
                        .on_hover_text(EFFORT_TIP);
                    ui.end_row();
                }
            });
            if ui
                .small_button("Defaults")
                .on_hover_text("Quick: Sonnet, medium; Normal: Opus, medium; Deep: Opus, high (Codex: its default model, low / medium / high).")
                .clicked()
            {
                *cfg.ai.modes_mut(backend) = match backend {
                    AiBackend::Api => crate::config::ModeSet::api_default(),
                    AiBackend::ClaudeCode => crate::config::ModeSet::claude_code_default(),
                    AiBackend::Codex => crate::config::ModeSet::codex_default(),
                    _ => return,
                };
                self.custom_model.retain(|(b, _)| *b != backend);
            }
        });
    }

    fn chat(&mut self, ui: &mut egui::Ui) {
        if self.items.is_empty() {
            ui.label(RichText::new("Ask for a game (\"a Snake game for the 48K\"), a change, or help with a bug. The AI builds and runs the project in the machine on screen.").weak());
        }
        let mut full = None;
        let shown = self.full.as_ref().map(|(k, _)| *k);
        let full_tex = self.full.as_ref().map(|(_, t)| t.clone());
        for (i, item) in self.items.iter().enumerate() {
            match item {
                Item::User(t) => {
                    egui::Frame::new()
                        .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.35))
                        .inner_margin(6.0)
                        .corner_radius(6.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(t);
                        });
                }
                Item::Assistant { text, thinking } => {
                    if !thinking.is_empty() {
                        egui::CollapsingHeader::new(RichText::new("Thinking").small().weak())
                            .id_salt(("think", i))
                            .show(ui, |ui| {
                                ui.label(RichText::new(thinking).small().italics().weak());
                            });
                    }
                    if !text.is_empty() {
                        super::help::markdown(ui, text);
                    }
                }
                Item::Tool { name, input, result, thumbs, .. } => {
                    egui::Frame::group(ui.style()).inner_margin(4.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            let icon = match result {
                                None => "⏳",
                                Some((true, _)) => "✖",
                                Some((false, _)) => "✔",
                            };
                            match tool_words(name) {
                                Some(w) => {
                                    ui.label(RichText::new(format!("{icon} {w}")).strong());
                                    ui.label(RichText::new(name.as_str()).monospace().small().weak());
                                }
                                None => {
                                    ui.label(RichText::new(format!("{icon} {name}")).monospace().strong());
                                }
                            }
                            if !input.is_empty() {
                                ui.add(egui::Label::new(RichText::new(input_line(input)).monospace().small().weak()).truncate());
                            }
                        });
                        if input.len() > 60 {
                            egui::CollapsingHeader::new(RichText::new("Input").small().weak()).id_salt(("tool-in", i)).show(
                                ui,
                                |ui| {
                                    ui.label(RichText::new(pretty_input(input)).monospace());
                                },
                            );
                        }
                        if let Some((err, text)) = result {
                            let first: String = text.lines().take(2).collect::<Vec<_>>().join(" · ");
                            let c = if *err { ui.visuals().warn_fg_color } else { ui.visuals().text_color() };
                            egui::CollapsingHeader::new(
                                RichText::new(first.chars().take(120).collect::<String>()).small().color(c),
                            )
                            .id_salt(("tool", i))
                            .show(ui, |ui| {
                                ui.label(RichText::new(text).monospace().small());
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (j, (t, png)) in thumbs.iter().enumerate() {
                                let open = shown == Some((i, j));
                                let tip = if open { "Hide the full size picture" } else { "Full size" };
                                if ui
                                    .add(egui::Image::new((t.id(), t.size_vec2())).sense(egui::Sense::click()))
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    full = Some((i, j, png.clone(), open));
                                }
                            }
                        });
                        // The full size picture, in the card (scaled down to fit).
                        if let (Some((fi, fj)), Some(tex)) = (shown, &full_tex)
                            && fi == i
                            && thumbs.len() > fj
                        {
                            let size = tex.size_vec2();
                            let k = (ui.available_width() / size.x).min(1.0);
                            let r = ui
                                .add(egui::Image::new((tex.id(), size * k)).sense(egui::Sense::click()))
                                .on_hover_text("Click to hide");
                            if r.clicked() {
                                full = Some((fi, fj, Vec::new(), true));
                            }
                        }
                    });
                }
                Item::Notice(n) => {
                    ui.label(RichText::new(format!("ℹ {n}")).small().weak());
                }
                Item::Error(e) => {
                    ui.label(RichText::new(format!("⚠ {e}")).color(ui.visuals().warn_fg_color));
                }
            }
        }
        match full {
            Some((_, _, _, true)) => self.full = None,
            Some((i, j, png, false)) => {
                if let Ok(img) = zx_gfx::Image::decode_png(&png) {
                    let tex =
                        ui.ctx().load_texture("ai-full", crate::imageio::to_egui(&img), egui::TextureOptions::NEAREST);
                    self.full = Some(((i, j), tex));
                }
            }
            None => {}
        }
    }
}

/// What an approval is about, in words.
/// File writes (new or changed project files, the build's tapes), as
/// opposed to long machine runs.
/// One mode's model: a preset or a custom name (Codex: a name, empty for
/// its default). Returns Some(custom) when the user switched between a
/// preset and the custom field.
fn model_ui(
    ui: &mut egui::Ui,
    backend: AiBackend,
    mode: AiMode,
    choice: &mut ModeChoice,
    custom_flag: bool,
    tip: &str,
) -> Option<bool> {
    let presets = model_presets(backend);
    if presets.is_empty() {
        ui.add(egui::TextEdit::singleline(&mut choice.model).hint_text("Codex's default").desired_width(170.0))
            .on_hover_text(tip);
        return None;
    }
    let preset = presets.iter().find(|(v, _)| v.eq_ignore_ascii_case(choice.model.trim())).map(|(_, l)| *l);
    let custom = custom_flag || preset.is_none();
    let mut switched = None;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(("ai-mode-model", backend as u8, mode as u8))
            .selected_text(if custom { "Custom" } else { preset.unwrap_or("") })
            .width(if custom { 80.0 } else { 170.0 })
            .show_ui(ui, |ui| {
                for (value, label) in presets {
                    if ui.selectable_label(!custom && preset == Some(*label), *label).clicked() {
                        choice.model = value.to_string();
                        switched = Some(false);
                    }
                }
                if ui.selectable_label(custom, "Custom…").clicked() && !custom {
                    switched = Some(true);
                }
            })
            .response
            .on_hover_text(tip);
        if custom {
            ui.add(egui::TextEdit::singleline(&mut choice.model).hint_text("a model name").desired_width(86.0))
                .on_hover_text(tip);
        }
    });
    switched
}

fn is_file_change(kind: &ferrite_ai::tools::ApprovalKind) -> bool {
    !matches!(kind, ferrite_ai::tools::ApprovalKind::LongRun { .. })
}

fn approval_text(kind: &ferrite_ai::tools::ApprovalKind) -> String {
    use ferrite_ai::tools::ApprovalKind as K;
    match kind {
        K::CreateFile { path } => format!("create {path}"),
        K::OverwriteFile { path } => format!("change {path}"),
        K::BuildOutput { paths } => format!("write {}", paths.join(", ")),
        K::LongRun { frames } => format!("run the machine for {:.0} s", *frames as f64 / 50.0),
        #[allow(unreachable_patterns)]
        other => format!("{other:?}"),
    }
}

/// The visual tests' proposal: a small change to a game's main loop.
fn demo_proposal() -> ferrite_ai::tools::Proposal {
    let before = "\
move_bat:
        ld a,(keys)
        bit 0,a
        jr z,.right
        ld a,(bat_x)
        sub 2                   ; speed
        jr c,.done
        ld (bat_x),a
.right: ld a,(keys)
        bit 1,a
        ret z
        ld a,(bat_x)
        add a,2                 ; speed
        cp 224
        ret nc
        ld (bat_x),a
.done:  ret
";
    let after = before.replace("sub 2                   ; speed", "sub BAT_SPEED")
        .replace("add a,2                 ; speed", "add a,BAT_SPEED")
        .replace("move_bat:\n", "BAT_SPEED equ 3\n\nmove_bat:\n");
    ferrite_ai::tools::Proposal {
        path: "main.asm".into(),
        before: Some(before.as_bytes().to_vec()),
        after: after.into_bytes(),
        pictures: Vec::new(),
    }
}

/// An accepted AI file change, for "Undo AI change".
struct AiUndo {
    path: PathBuf,
    /// The path as the designer named it.
    name: String,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

/// The approval card's view of a proposal: the diff of a text file, the
/// pictures of an image file, or the sizes of any other.
struct Card {
    proposal: Option<ferrite_ai::tools::Proposal>,
    /// A source file's cost: the program's bytes and the changed lines'
    /// T-states, after minus before (or why it could not be measured).
    cost: Option<Result<crate::proposal_cost::CostDelta, String>>,
    diff: Option<super::diff::Diff>,
    /// A picture file: before (None: new) and after.
    pictures: Option<(Option<egui::TextureHandle>, Option<egui::TextureHandle>)>,
}

impl Card {
    fn new(ctx: &egui::Context, p: Option<&ferrite_ai::tools::Proposal>, project: Option<&std::path::Path>) -> Card {
        let Some(p) = p else { return Card { proposal: None, cost: None, diff: None, pictures: None } };
        let cost = match project {
            Some(dir) if crate::proposal_cost::is_source(&p.path) && dir.join(crate::project::MANIFEST).is_file() => {
                Some(crate::proposal_cost::proposal_cost(dir, &p.path, &p.after))
            }
            _ => None,
        };
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let before = p.before.as_deref().map(text);
        let diff = match (before, text(&p.after)) {
            (None, Some(a)) => Some(super::diff::diff("", &a, 3)),
            (Some(Some(b)), Some(a)) => Some(super::diff::diff(&b, &a, 3)),
            _ => None,
        };
        let png = p.path.to_ascii_lowercase().ends_with(".png");
        let tex = |name: &str, bytes: &[u8]| {
            let img = zx_gfx::Image::decode_png(bytes).ok()?;
            Some(ctx.load_texture(name, crate::imageio::to_egui(&img), egui::TextureOptions::NEAREST))
        };
        let pictures = png.then(|| {
            (p.before.as_deref().and_then(|b| tex("ai-before", b)), tex("ai-after", &p.after))
        });
        Card { proposal: Some(p.clone()), cost, diff: if png { None } else { diff }, pictures }
    }

    fn ui(&self, ui: &mut egui::Ui) {
        let Some(p) = &self.proposal else { return };
        let lines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count();
        // The size of the change.
        let size = match (&p.before, &self.diff) {
            (Some(b), Some(d)) => format!(
                "{}: {} lines, now {} (+{} −{})",
                p.path,
                lines(b),
                lines(&p.after),
                d.added,
                d.removed
            ),
            (None, Some(_)) => format!("{}: a new file, {} lines", p.path, lines(&p.after)),
            (Some(b), None) => format!("{}: {} bytes, now {}", p.path, b.len(), p.after.len()),
            (None, None) => format!("{}: a new file, {} bytes", p.path, p.after.len()),
        };
        ui.label(RichText::new(size).small().strong());
        match &self.cost {
            Some(Ok(c)) => {
                ui.label(RichText::new(format!("Cost: {}", c.text())).small().strong())
                    .on_hover_text(
                        "Both versions assembled: the program's size after minus before, and the T-states of the \
                         changed lines with each instruction run once (no loops, no contention).",
                    );
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Cost not measured: {e}")).small().weak());
            }
            None => {}
        }
        if let Some(d) = &self.diff {
            if d.added + d.removed == 0 {
                ui.label(RichText::new("No change to the text").small().weak());
            }
            egui::Frame::new().fill(crate::ui::theme::BG_CODE).inner_margin(4.0).corner_radius(3.0).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("ai-diff").max_height(220.0).auto_shrink([false, true]).show(
                    ui,
                    |ui| {
                        use super::diff::Line;
                        use crate::ui::theme;
                        // Line numbers: the new file's, or the old one's
                        // for a removed line.
                        let (mut old, mut new) = (1usize, 1usize);
                        for l in &d.lines {
                            let (n, t, c) = match l {
                                Line::Same(t) => {
                                    old += 1;
                                    new += 1;
                                    (new - 1, format!("  {t}"), theme::TEXT_WEAK)
                                }
                                Line::Added(t) => {
                                    new += 1;
                                    (new - 1, format!("+ {t}"), theme::OK)
                                }
                                Line::Removed(t) => {
                                    old += 1;
                                    (old - 1, format!("- {t}"), theme::ERROR)
                                }
                                Line::Skipped(k) => {
                                    old += k;
                                    new += k;
                                    let t = format!("⋯ {k} unchanged line{}", if *k == 1 { "" } else { "s" });
                                    ui.label(RichText::new(t).monospace().color(theme::TEXT_WEAK));
                                    continue;
                                }
                            };
                            let t = format!("{n:>4} {t}");
                            // Cut long lines (the whole line on hover) so
                            // the card stays inside a narrow dock.
                            ui.add(egui::Label::new(RichText::new(t).monospace().color(c)).truncate());
                        }
                    },
                );
            });
        }
        if let Some((before, after)) = &self.pictures {
            ui.horizontal(|ui| {
                for (label, t) in [("Before", before), ("After", after)] {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(label).small().weak());
                        match t {
                            Some(t) => {
                                let s = t.size_vec2();
                                let k = (160.0 / s.y.max(1.0)).min(2.0);
                                ui.image((t.id(), s * k));
                            }
                            None => {
                                ui.label(RichText::new("(none)").small().weak());
                            }
                        }
                    });
                }
            });
        }
        // U5.0: proposal pictures
        if !p.pictures.is_empty() { crate::ui::gfx::proposal_pictures(ui, &p.pictures); }
    }
}

/// A tool's name in words, for its card.
fn tool_words(name: &str) -> Option<&'static str> {
    Some(match name {
        "read_file" => "Read a file",
        "write_file" => "Write a file",
        "patch_file" => "Change a file",
        "list_files" => "List the files",
        "new_project" => "Start a project",
        "project_info" => "Look at the project",
        "assemble" | "compile" => "Compile",
        "build" => "Build",
        "run_build" => "Build and run",
        "run_tests" => "Run the tests",
        "run_frames" => "Run the machine",
        "screenshot" => "Look at the screen",
        "screen_text" => "Read the screen",
        "type_text" => "Type",
        "load_file" => "Load a file",
        "machine_reset" => "Reset the machine",
        "read_memory" => "Read memory",
        "write_memory" => "Write memory",
        "disassemble" => "Disassemble",
        "frame_budget" => "Measure the frame",
        "convert_image" => "Convert a picture",
        "make_graphics" => "Make graphics",
        "gfx_propose" => "Propose graphics",
        "gfx_render" => "Draw graphics",
        "make_map" => "Make map rooms",
        "music" => "Music",
        "sound_effect" => "Sound effect",
        "save_state" => "Save the machine",
        "restore_state" => "Restore the machine",
        _ => return None,
    })
}

/// A proposal's size in words: "+4 −2 lines" or "a new file, 19 lines".
fn change_size(p: &ferrite_ai::tools::Proposal) -> String {
    let lines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count();
    let text = |b: &[u8]| std::str::from_utf8(b).ok().map(str::to_string);
    match (p.before.as_deref(), text(&p.after)) {
        (None, Some(_)) => format!("a new file, {} lines", lines(&p.after)),
        (Some(b), Some(a)) => match text(b) {
            Some(b) => {
                let d = super::diff::diff(&b, &a, 0);
                format!("+{} −{} lines", d.added, d.removed)
            }
            None => format!("{} bytes, now {}", b.len(), p.after.len()),
        },
        (None, None) => format!("a new file, {} bytes", p.after.len()),
        (Some(b), None) => format!("{} bytes, now {}", b.len(), p.after.len()),
    }
}

/// A tool's input on one line: `key: value` pairs, long values cut.
fn input_line(input: &str) -> String {
    let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(input) else {
        return input.chars().take(120).collect();
    };
    let parts: Vec<String> = keys_in_order(&m)
        .map(|(k, v)| {
            let v = match v {
                serde_json::Value::String(s) => {
                    let first = s.lines().next().unwrap_or("");
                    let more = s.lines().count() > 1 || first.chars().count() > 40;
                    format!("{}{}", first.chars().take(40).collect::<String>(), if more { "…" } else { "" })
                }
                o => {
                    let t = o.to_string();
                    if t.chars().count() > 40 { format!("{}…", t.chars().take(40).collect::<String>()) } else { t }
                }
            };
            format!("{k}: {v}")
        })
        .collect();
    parts.join(" · ")
}

/// A tool's input, what it works on first (path, name, file).
fn keys_in_order(m: &serde_json::Map<String, serde_json::Value>) -> impl Iterator<Item = (&String, &serde_json::Value)> {
    const FIRST: [&str; 4] = ["path", "file", "name", "output"];
    let rank = |k: &str| FIRST.iter().position(|f| *f == k).unwrap_or(FIRST.len());
    let mut v: Vec<_> = m.iter().collect();
    v.sort_by_key(|(k, _)| rank(k));
    v.into_iter()
}

/// A tool's input in full, readable: strings with their line breaks.
fn pretty_input(input: &str) -> String {
    let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(input) else {
        return input.to_string();
    };
    let mut out = String::new();
    for (k, v) in keys_in_order(&m) {
        match v {
            serde_json::Value::String(s) if s.contains('\n') => {
                out.push_str(&format!("{k}:\n"));
                for l in s.lines() {
                    out.push_str(&format!("    {l}\n"));
                }
            }
            serde_json::Value::String(s) => out.push_str(&format!("{k}: {s}\n")),
            o => out.push_str(&format!("{k}: {}\n", serde_json::to_string_pretty(o).unwrap_or_default())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiMode;
    use crate::script::Harness;

    fn change(path: &str, before: Option<&str>, after: &str) -> ApprovalRequest {
        ApprovalRequest {
            tool: "write_file".into(),
            kind: if before.is_some() {
                ferrite_ai::tools::ApprovalKind::OverwriteFile { path: path.into() }
            } else {
                ferrite_ai::tools::ApprovalKind::CreateFile { path: path.into() }
            },
            summary: format!("change {path}"),
            proposal: Some(ferrite_ai::tools::Proposal {
                path: path.into(),
                before: before.map(|b| b.as_bytes().to_vec()),
                after: after.as_bytes().to_vec(),
                pictures: Vec::new(),
            }),
        }
    }

    #[test]
    fn close_project_rejects_pending_approval_and_preserves_draft() {
        let mut panel = DesignerPanel::default();
        panel.project_dir = Some("old-project".into());
        panel.input = "unfinished question".into();
        panel.key = Some("fixture".into());
        panel.demo_pending_approval();
        let reply = panel.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        panel.chat_allows_files = true;
        let cfg = Config::default();
        panel.capture = Some(PendingSend {
            text: panel.input.clone(), context: "old Studio window".into(), settings: panel.settings(&cfg),
            choice: cfg.ai.current().clone(), speed: cfg.ai.mode, project: "old-project".into(),
        });

        panel.project_closed();
        assert!(matches!(reply.try_recv(), Ok(Approval::Deny(_))));
        assert!(!panel.capture_pending() && !panel.running && !panel.chat_allows_files);
        panel.capture_ready(Ok(vec![0]));
        assert!(panel.project_dir.is_none() && panel.items.is_empty());
        assert_eq!(panel.input, "unfinished question");
        assert_eq!(panel.session_key(AiBackend::Api).map(|(_, k)| k), Some("fixture"));
    }

    /// The card shows the change as a diff with its size; Accept answers.
    #[test]
    fn approval_card_shows_the_diff() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.designer.detect_started = true; // no CLI detection in tests
        h.ui.open_tab(crate::config::TabId::Designer);
        let p = demo_proposal();
        let rx = h.ui.designer.test_approval(ApprovalRequest {
            tool: "patch_file".into(),
            kind: ferrite_ai::tools::ApprovalKind::OverwriteFile { path: "main.asm".into() },
            summary: "change main.asm".into(),
            proposal: Some(p),
        });
        let failures = h.run(
            "wait 5\nexpect text \"+ BAT_SPEED equ 3\"\nexpect text \"sub 2                   ; speed\"\n\
             expect text \"main.asm: 17 lines, now 19 (+4 −2)\"\nexpect text \"Allow edits for this chat\"\n\
             click \"✔ Accept\"\nwait 3\nexpect no-text \"+ BAT_SPEED equ 3\"",
            500,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert!(matches!(rx.try_recv(), Ok(Approval::Allow)));
        // Ctrl+Enter accepts too (with the designer's tab holding the keys).
        let rx = h.ui.designer.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        let failures = h.run("wait 3\nclick \"+ halt\"\nwait 2\nexpect focus tool\nkey Ctrl+Enter\nwait 3", 200);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(matches!(rx.try_recv(), Ok(Approval::Allow)));
        // Esc rejects (the keys stay with the tool), but not while the
        // Spectrum has the keys: then Esc is the game's.
        let rx = h.ui.designer.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        let failures = h.run("wait 3\nclick \"+ halt\"\nwait 2\nkey Escape\nwait 3\nexpect focus tool", 200);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(matches!(rx.try_recv(), Ok(Approval::Deny(_))));
        let rx = h.ui.designer.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        let failures = h.run("wait 3\nclick picture\nwait 2\nexpect focus spectrum\nkey Escape\nwait 3", 200);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(rx.try_recv().is_err(), "still waiting");
        assert!(h.ui.designer.approval.is_some());
    }

    /// With a project open, a source proposal's card says what it costs:
    /// the program's bytes and the changed lines' T-states.
    #[test]
    fn approval_card_shows_the_cost() {
        let dir = std::env::temp_dir().join(format!("ferrite-ai-cost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let src = std::fs::read_to_string(dir.join("main.asm")).unwrap();
        let after = src.replacen("main:   halt", "main:   halt\n        ld b,4", 1);
        let mut h = Harness::new(UiMode::Studio);
        h.ui.designer.detect_started = true;
        h.ui.project.set_project(&dir, &mut h.cfg).unwrap();
        h.ui.open_tab(crate::config::TabId::Designer);
        let _rx = h.ui.designer.test_approval(change("main.asm", Some(&src), &after));
        let failures = h.run("wait 5\nexpect text \"Cost: +2 bytes, +7 T (the changed lines once each)\"", 200);
        assert!(failures.is_empty(), "{failures:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each accepted change is one undo step; undo puts the file back (or
    /// removes a new one), and refuses when the file changed since.
    #[test]
    fn accepted_changes_undo() {
        let dir = std::env::temp_dir().join(format!("ferrite-ai-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.asm"), "nop\n").unwrap();
        let mut d = DesignerPanel::default();
        d.project_dir = Some(dir.clone());

        let rx = d.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        d.answer(Approval::Allow, Some(&dir));
        assert!(matches!(rx.try_recv(), Ok(Approval::Allow)));
        std::fs::write(dir.join("main.asm"), "halt\n").unwrap(); // the tool writes
        // Allowed for this chat: the next change is accepted at once and
        // is still an undo step.
        d.chat_allows_files = true;
        let rx = d.test_approval(change("new.asm", None, "ret\n"));
        assert!(matches!(rx.try_recv(), Ok(Approval::Allow)));
        assert!(d.approval.is_none());
        std::fs::write(dir.join("new.asm"), "ret\n").unwrap();
        assert_eq!(d.undo.len(), 2);

        d.undo_ai_change();
        assert!(!dir.join("new.asm").exists(), "a created file is removed");
        d.undo_ai_change();
        assert_eq!(std::fs::read_to_string(dir.join("main.asm")).unwrap(), "nop\n");

        // Changed since: refused, the file is left alone.
        d.chat_allows_files = false;
        let _rx = d.test_approval(change("main.asm", Some("nop\n"), "halt\n"));
        d.answer(Approval::Allow, Some(&dir));
        std::fs::write(dir.join("main.asm"), "edited by hand\n").unwrap();
        d.undo_ai_change();
        assert_eq!(std::fs::read_to_string(dir.join("main.asm")).unwrap(), "edited by hand\n");
        assert!(matches!(d.items.last(), Some(Item::Error(e)) if e.contains("changed since")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_inputs_read_well() {
        let input = r#"{"path":"main.asm","content":"org 32768\nld a,2\nret\n","replace_all":false}"#;
        assert_eq!(input_line(input), "path: main.asm · content: org 32768… · replace_all: false");
        let p = pretty_input(input);
        assert!(p.contains("content:\n    org 32768\n    ld a,2\n"), "{p}");
    }
}
