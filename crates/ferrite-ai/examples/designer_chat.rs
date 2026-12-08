//! A terminal chat with the AI game designer: a minimal host for
//! `DesignerSession` (the desktop app's panel does the same with a UI).
//!
//! THIS CALLS THE CLAUDE API (costs money; sends your messages, the
//! project's tool results and screenshots to Anthropic).
//!
//! ```sh
//! ANTHROPIC_API_KEY=... cargo run -p ferrite-ai --example designer_chat -- DIR
//! ```
//!
//! File writes and long runs ask for confirmation on the terminal; Ctrl-C
//! twice quits.

use std::io::{BufRead, Write};
use std::sync::Arc;

use ferrite_ai::Workspace;
use ferrite_ai::designer::{Approval, DesignerConfig, DesignerEvent, DesignerSession};
use ferrite_ai::tools::ApprovalRequest;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "designer-project".into());
    let ws = Workspace::new(&dir).expect("project directory").into_shared();
    let mut session = DesignerSession::new(DesignerConfig::default(), ws).expect("session");
    session.set_approval_policy(Arc::new(|r: &ApprovalRequest| {
        eprint!("\nallow: {} ({})? [y/N] ", r.summary, r.tool);
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        if line.trim().eq_ignore_ascii_case("y") { Approval::Allow } else { Approval::Deny("declined at the terminal".into()) }
    }));
    eprintln!("Ferrite AI designer on {dir} ({} earlier messages). Type a message; an empty line quits.", session.messages().len());
    loop {
        eprint!("\n> ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        let r = session.send(line.trim(), |e| match e {
            DesignerEvent::TextDelta(t) => {
                print!("{t}");
                let _ = std::io::stdout().flush();
            }
            DesignerEvent::ThinkingDelta(t) => eprint!("\x1b[2m{t}\x1b[0m"),
            DesignerEvent::ToolCallReady { name, input, .. } => eprintln!("\n[{name} {input}]"),
            DesignerEvent::ToolResult { name, is_error, text, images, .. } => {
                let first = text.lines().next().unwrap_or("");
                eprintln!("[{name}{}: {first}{}]", if is_error { " ERROR" } else { "" }, if images.is_empty() { "" } else { " +image" });
            }
            DesignerEvent::Usage { total_cost_usd, request, .. } => {
                eprintln!("\n[{} in (+{} cached) / {} out, total ${total_cost_usd:.3}]", request.input_tokens, request.cache_read_input_tokens, request.output_tokens)
            }
            DesignerEvent::Retrying { reason, delay, .. } => eprintln!("\n[retrying in {delay:?}: {reason}]"),
            DesignerEvent::Refusal { explanation, .. } => eprintln!("\n[declined: {}]", explanation.unwrap_or_default()),
            DesignerEvent::Notice(n) => eprintln!("\n[{n}]"),
            DesignerEvent::Error { message, .. } => eprintln!("\n[error: {message}]"),
            _ => {}
        });
        if let Err(e) = r {
            eprintln!("\nerror: {e}");
        }
    }
}
