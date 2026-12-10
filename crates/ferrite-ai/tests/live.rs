//! One live smoke test against the real Claude API. It costs money and
//! sends this prompt (and the tool results: screen text, a screenshot) to
//! Anthropic, so it is ignored by default and also needs FERRITE_AI_LIVE=1:
//!
//! ```sh
//! FERRITE_AI_LIVE=1 ANTHROPIC_API_KEY=... cargo test -p ferrite-ai --test live -- --ignored --nocapture
//! ```
//!
//! Optional: FERRITE_AI_MODEL (default claude-opus-5-5). It uses effort
//! "low" and a $0.50 budget.

use ferrite_ai::Workspace;
use ferrite_ai::designer::{DesignerConfig, DesignerEvent, DesignerSession, StopKind};

#[test]
#[ignore = "live API call: needs FERRITE_AI_LIVE=1 and credentials; costs money"]
fn live_smoke() {
    if std::env::var("FERRITE_AI_LIVE").as_deref() != Ok("1") {
        eprintln!("FERRITE_AI_LIVE is not 1: not calling the API");
        return;
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-live-{}", std::process::id()));
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let cfg = DesignerConfig {
        model: std::env::var("FERRITE_AI_MODEL").unwrap_or_else(|_| ferrite_ai::designer::DEFAULT_MODEL.into()),
        effort: "low".into(),
        max_tokens: 16_000,
        max_cost_per_send_usd: Some(0.50),
        max_requests_per_send: 6,
        ..Default::default()
    };
    let mut s = DesignerSession::new(cfg, ws.clone()).unwrap();
    let mut tools = Vec::new();
    let mut cache_reads = Vec::new();
    let out = s
        .send(
            "Smoke test of the Ferrite tools: use type_text to enter PRINT 2+2 in BASIC, then tell me in one short \
             sentence what the screen shows. Do nothing else.",
            |e| match e {
                DesignerEvent::TextDelta(t) => eprint!("{t}"),
                DesignerEvent::ToolCallReady { name, input, .. } => {
                    eprintln!("\n[tool {name} {input}]");
                    tools.push(name);
                }
                DesignerEvent::Usage { request, request_cost_usd, .. } => {
                    eprintln!("\n[usage {request:?} ${request_cost_usd:.4}]");
                    cache_reads.push(request.cache_read_input_tokens);
                }
                DesignerEvent::Retrying { reason, delay, .. } => eprintln!("\n[retry in {delay:?}: {reason}]"),
                DesignerEvent::Refusal { category, explanation } => eprintln!("\n[refusal {category:?}: {explanation:?}]"),
                DesignerEvent::Notice(n) => eprintln!("\n[notice {n}]"),
                _ => {}
            },
        )
        .expect("the API call failed");
    eprintln!("\noutcome: {out:?}");
    assert_eq!(out.stop, StopKind::EndTurn);
    assert!(tools.iter().any(|t| t == "type_text"), "the model did not use type_text: {tools:?}");
    assert!(ferrite_ai::ocr::contains(&ws.lock().unwrap().machine, "4"));
    assert!(out.text.contains('4'), "{}", out.text);
    // The second request should read the cached tools + system prompt.
    if cache_reads.len() > 1 {
        assert!(cache_reads[1] > 0, "prompt cache not read: {cache_reads:?}");
    }
}

/// Run explicitly against an installed, tool-capable Ollama model. Only the
/// disposable project below and the built-in tool descriptions enter the chat.
#[test]
#[ignore = "requires a local Ollama server and downloaded tool-calling model"]
fn local_ollama_reads_project() {
    use ferrite_ai::designer::{Approval, ChatProtocol};
    use ferrite_ai::tools::ApprovalRequest;
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ollama-{}", std::process::id()));
    let workspace = Workspace::new(&dir).unwrap();
    let expected = format!("ZX-{}", std::process::id());
    workspace.write("marker.txt", expected.as_bytes()).unwrap();
    let cfg = DesignerConfig {
        model: std::env::var("FERRITE_OLLAMA_MODEL").unwrap_or_else(|_| "qwen3:8b".into()),
        chat: Some(ChatProtocol::Ollama),
        base_url: "http://127.0.0.1:11434/v1".into(),
        max_requests_per_send: 4,
        max_retries: 0,
        max_tokens: 4096,
        persist: false,
        resume: false,
        ..Default::default()
    };
    let mut session = DesignerSession::new(cfg, workspace.into_shared()).unwrap();
    session.set_approval_policy(std::sync::Arc::new(|_: &ApprovalRequest| Approval::Deny("Read-only test".into())));
    let mut read_marker = false;
    let result = session.send("Use read_file to read marker.txt. Reply with the exact marker you found.", |e| {
        if let DesignerEvent::ToolCallReady { name, input, .. } = e {
            read_marker |= name == "read_file" && input["path"] == "marker.txt";
        }
    });
    std::fs::remove_dir_all(dir).unwrap();
    let answer = result.expect("Ollama did not complete the local request");
    assert!(read_marker && answer.text.contains(&expected), "Expected a tool read and the marker");
}
