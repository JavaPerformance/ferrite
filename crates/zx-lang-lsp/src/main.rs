//! zx-lang-server: the studio's language service (`crates/zx-lang`: asm,
//! C and BASIC) for other editors, over LSP 3.17 on stdio (U7.5,
//! docs/studio/EDITORS.md).
//!
//! Two threads:
//!
//! * **The reader** (this file) reads every message as it comes. It
//!   answers `initialize`, keeps the open documents' texts (incremental
//!   `didChange` applied at once), records `$/cancelRequest`, and passes
//!   everything else to the worker with a snapshot of the document's text.
//!   Edits never wait for the worker, however slow a request is.
//! * **The worker** (`worker.rs`) owns the `zx_lang::Project`s (they are
//!   not `Send`), one per game folder, and answers requests in order; a
//!   request cancelled before it starts (or while it loops) is answered
//!   with `RequestCancelled`. Diagnostics are published 150 ms after the
//!   last change of a document (debounced), when no request is waiting,
//!   with the version of the text checked.

mod conv;
mod rpc;
mod worker;

use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Value, json};

use conv::Enc;
use rpc::Out;
use worker::{Job, Snap};

/// An open document's text, as the client has it.
pub struct DocText {
    pub version: i32,
    pub text: Arc<String>,
    pub lang_id: String,
    pub changed: Instant,
}

/// What the reader and the worker share.
#[derive(Default)]
pub struct Shared {
    pub docs: Mutex<HashMap<String, DocText>>,
    /// Ids (`rpc::id_key`) of requests the client cancelled.
    pub cancelled: Mutex<HashSet<String>>,
}

impl Shared {
    pub fn is_cancelled(&self, id: &Value) -> bool {
        self.cancelled.lock().unwrap_or_else(|e| e.into_inner()).contains(&rpc::id_key(id))
    }

    pub fn take_cancelled(&self, id: &Value) -> bool {
        self.cancelled.lock().unwrap_or_else(|e| e.into_inner()).remove(&rpc::id_key(id))
    }

    pub fn snapshot(&self, uri: &str) -> Option<Snap> {
        let docs = self.docs.lock().unwrap_or_else(|e| e.into_inner());
        docs.get(uri).map(|d| Snap { version: d.version, text: d.text.clone() })
    }
}

const HELP: &str = "zx-lang-server: Ferrite's language service for asm, C and BASIC over LSP (stdio)

Usage: zx-lang-server [--stdio]

Started by an editor (VS Code, Zed, Neovim, Helix, Emacs): see
docs/studio/EDITORS.md. The project of a file is the nearest folder above
it with ferrite-game.toml.

Environment:
  ZX_LANG_SERVER_CACHE  where generated headers (kit.h, asm.h) are written for
                        go-to-definition (default: $XDG_CACHE_HOME/zx-lang-server)
  ZX_LANG_SERVER_LOG    1: log each message's method and time to stderr";

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("zx-lang-server {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return std::process::ExitCode::SUCCESS;
    }
    if let Some(a) = args.iter().find(|a| a.as_str() != "--stdio") {
        eprintln!("zx-lang-server: unknown argument {a} (only stdio is spoken; --help)");
        return std::process::ExitCode::from(2);
    }
    let out = Out::stdout();
    let shared = Arc::new(Shared::default());
    let (tx, rx) = channel::<Job>();
    {
        let (out, shared) = (out.clone(), shared.clone());
        // The front ends recurse: a deep stack, as the build's own threads.
        std::thread::Builder::new()
            .name("zx-lang-worker".into())
            .stack_size(64 << 20)
            .spawn(move || worker::run(rx, shared, out))
            .expect("the worker thread");
    }
    let code = read_loop(&out, &shared, &tx);
    std::process::ExitCode::from(code as u8)
}

fn log_on() -> bool {
    std::env::var_os("ZX_LANG_SERVER_LOG").is_some_and(|v| v != "0")
}

/// The capabilities the server really has.
fn capabilities(enc: Enc) -> Value {
    json!({
        "positionEncoding": enc.name(),
        "textDocumentSync": { "openClose": true, "change": 2, "save": { "includeText": false } },
        "hoverProvider": true,
        "completionProvider": { "triggerCharacters": [".", ">", "#"], "resolveProvider": false },
        "signatureHelpProvider": { "triggerCharacters": ["(", ","], "retriggerCharacters": [","] },
        "definitionProvider": true,
        "referencesProvider": true,
        "renameProvider": { "prepareProvider": true },
        "documentSymbolProvider": true,
        "workspaceSymbolProvider": true,
        "codeActionProvider": { "codeActionKinds": ["quickfix"] },
        "inlayHintProvider": { "resolveProvider": false },
    })
}

/// Read messages until `exit` or the end of input; the process's exit
/// code (0 only after `shutdown`).
fn read_loop(out: &Out, shared: &Arc<Shared>, tx: &Sender<Job>) -> i32 {
    let mut r = BufReader::new(io::stdin().lock());
    let (mut enc, mut initialized, mut shutdown) = (Enc::Utf16, false, false);
    let log = log_on();
    loop {
        let msg = match rpc::read_message(&mut r) {
            Ok(Some(Ok(m))) => m,
            Ok(Some(Err(e))) => {
                out.error(&Value::Null, rpc::PARSE_ERROR, &format!("not JSON: {e}"));
                continue;
            }
            Ok(None) | Err(_) => return if shutdown { 0 } else { 1 },
        };
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_string) else {
            // An answer to one of our requests (inlay hint refresh).
            continue;
        };
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        if log {
            eprintln!("zx-lang-server: <- {method} {}", id.as_ref().map(|i| i.to_string()).unwrap_or_default());
        }
        let uri = params.pointer("/textDocument/uri").and_then(Value::as_str).map(str::to_string);
        match (method.as_str(), id) {
            ("exit", _) => return if shutdown { 0 } else { 1 },
            ("initialize", Some(id)) => {
                let offered = params.pointer("/capabilities/general/positionEncodings").and_then(Value::as_array).cloned().unwrap_or_default();
                enc = if offered.iter().any(|e| e == "utf-32") { Enc::Utf32 } else { Enc::Utf16 };
                out.respond(&id, json!({ "capabilities": capabilities(enc), "serverInfo": { "name": "zx-lang-server", "version": env!("CARGO_PKG_VERSION") } }));
                initialized = true;
                let _ = tx.send(Job::Init { params, enc });
            }
            (_, Some(id)) if shutdown => out.error(&id, rpc::INVALID_REQUEST, "the server is shutting down"),
            (_, Some(id)) if !initialized => out.error(&id, rpc::SERVER_NOT_INITIALIZED, "initialize first"),
            ("shutdown", Some(id)) => {
                shutdown = true;
                // Answered by the worker, after the requests before it.
                let _ = tx.send(Job::Request { id, method, params, snap: None });
            }
            ("$/cancelRequest", None) => {
                if let Some(id) = params.get("id") {
                    shared.cancelled.lock().unwrap_or_else(|e| e.into_inner()).insert(rpc::id_key(id));
                }
            }
            ("textDocument/didOpen", None) => {
                let Some(uri) = uri else { continue };
                let td = &params["textDocument"];
                let text = td.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                let version = td.get("version").and_then(Value::as_i64).unwrap_or(0) as i32;
                let lang_id = td.get("languageId").and_then(Value::as_str).unwrap_or("").to_string();
                shared.docs.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    uri.clone(),
                    DocText { version, text: Arc::new(text), lang_id: lang_id.clone(), changed: Instant::now() },
                );
                let _ = tx.send(Job::Opened { uri, lang_id });
            }
            ("textDocument/didChange", None) => {
                let Some(uri) = uri else { continue };
                let version = params.pointer("/textDocument/version").and_then(Value::as_i64).map(|v| v as i32);
                {
                    let mut docs = shared.docs.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(d) = docs.get_mut(&uri) else { continue };
                    let t = Arc::make_mut(&mut d.text);
                    for ch in params.get("contentChanges").and_then(Value::as_array).into_iter().flatten() {
                        let new = ch.get("text").and_then(Value::as_str).unwrap_or("");
                        match ch.get("range") {
                            Some(range) => {
                                let at = |p: &str| {
                                    let l = range.pointer(&format!("/{p}/line")).and_then(Value::as_u64).unwrap_or(0) as u32;
                                    let c = range.pointer(&format!("/{p}/character")).and_then(Value::as_u64).unwrap_or(0) as u32;
                                    conv::offset(t, l, c, enc)
                                };
                                let (a, b) = (at("start"), at("end"));
                                t.replace_range(a..b.max(a), new);
                            }
                            None => *t = new.to_string(),
                        }
                    }
                    d.version = version.unwrap_or(d.version + 1);
                    d.changed = Instant::now();
                }
                let _ = tx.send(Job::Changed { uri });
            }
            ("textDocument/didSave", None) => {
                if let Some(uri) = uri {
                    let _ = tx.send(Job::Saved { uri });
                }
            }
            ("textDocument/didClose", None) => {
                if let Some(uri) = uri {
                    shared.docs.lock().unwrap_or_else(|e| e.into_inner()).remove(&uri);
                    let _ = tx.send(Job::Closed { uri });
                }
            }
            (_, Some(id)) => {
                let snap = uri.as_deref().and_then(|u| shared.snapshot(u));
                let _ = tx.send(Job::Request { id, method, params, snap });
            }
            // Other notifications (initialized, $/setTrace, configuration).
            (_, None) => {}
        }
    }
}
