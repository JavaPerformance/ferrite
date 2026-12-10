//! The designer loop against a local mock of the Messages API: a tiny
//! HTTP server that records every request and replays scripted SSE
//! streams. No request leaves the machine.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use ferrite_ai::Workspace;
use ferrite_ai::designer::{
    Approval, Credentials, DesignerConfig, DesignerError, DesignerEvent, DesignerSession, StopKind,
};
use ferrite_ai::tools::{ApprovalKind, ApprovalRequest};
use serde_json::{Value, json};

// ---------------------------------------------------------------- mock

#[derive(Clone, Debug)]
struct Recorded {
    path: String,
    headers: HashMap<String, String>,
    body: Value,
}

enum Reply {
    /// 200 with an SSE body.
    Sse(String),
    /// 200, SSE events sent one by one with a pause after the first `n`.
    Slow(Vec<String>, usize, Duration),
    Status(u16, Vec<(&'static str, String)>, String),
}

struct Mock {
    url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    replies: Arc<Mutex<VecDeque<Reply>>>,
}

impl Mock {
    fn start(replies: Vec<Reply>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let (rq, rp) = (requests.clone(), replies.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let (rq, rp) = (rq.clone(), rp.clone());
                std::thread::spawn(move || serve(conn, rq, rp));
            }
        });
        Mock { url, requests, replies }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    fn push(&self, r: Reply) {
        self.replies.lock().unwrap().push_back(r);
    }
}

fn serve(mut conn: TcpStream, requests: Arc<Mutex<Vec<Recorded>>>, replies: Arc<Mutex<VecDeque<Reply>>>) {
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    requests.lock().unwrap().push(Recorded { path, headers, body });
    let reply = replies.lock().unwrap().pop_front();
    let head = |code: u16, ctype: &str, extra: &[(&str, String)]| {
        let mut h = format!("HTTP/1.1 {code} X\r\ncontent-type: {ctype}\r\nconnection: close\r\n");
        for (k, v) in extra {
            h += &format!("{k}: {v}\r\n");
        }
        h + "\r\n"
    };
    match reply {
        Some(Reply::Sse(body)) => {
            let _ = conn.write_all(head(200, "text/event-stream", &[]).as_bytes());
            let _ = conn.write_all(body.as_bytes());
        }
        Some(Reply::Slow(events, n, pause)) => {
            let _ = conn.write_all(head(200, "text/event-stream", &[]).as_bytes());
            for (i, e) in events.iter().enumerate() {
                if conn.write_all(e.as_bytes()).is_err() {
                    return;
                }
                let _ = conn.flush();
                if i + 1 == n {
                    std::thread::sleep(pause);
                }
            }
        }
        Some(Reply::Status(code, extra, body)) => {
            let mut extra = extra;
            extra.push(("content-length", body.len().to_string()));
            let _ = conn.write_all(head(code, "application/json", &extra).as_bytes());
            let _ = conn.write_all(body.as_bytes());
        }
        None => {
            let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"mock: no scripted reply"}}"#;
            let _ = conn.write_all(head(400, "application/json", &[("content-length", body.len().to_string())]).as_bytes());
            let _ = conn.write_all(body.as_bytes());
        }
    }
    let _ = conn.flush();
}

// ---------------------------------------------------------------- SSE

fn ev(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

struct Msg {
    events: Vec<String>,
    index: usize,
}

impl Msg {
    fn new(usage: Value) -> Msg {
        Msg::model("claude-opus-5-5", usage)
    }

    fn model(model: &str, usage: Value) -> Msg {
        let start = ev(
            "message_start",
            json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null, "usage": usage}}),
        );
        Msg { events: vec![start, ev("ping", json!({"type": "ping"}))], index: 0 }
    }

    fn block(mut self, start: Value, deltas: Vec<Value>) -> Msg {
        let i = self.index;
        self.events.push(ev("content_block_start", json!({"type": "content_block_start", "index": i, "content_block": start})));
        for d in deltas {
            self.events.push(ev("content_block_delta", json!({"type": "content_block_delta", "index": i, "delta": d})));
        }
        self.events.push(ev("content_block_stop", json!({"type": "content_block_stop", "index": i})));
        self.index += 1;
        self
    }

    fn thinking(self, text: &str, sig: &str) -> Msg {
        self.block(
            json!({"type": "thinking", "thinking": "", "signature": ""}),
            vec![json!({"type": "thinking_delta", "thinking": text}), json!({"type": "signature_delta", "signature": sig})],
        )
    }

    fn text(self, parts: &[&str]) -> Msg {
        self.block(json!({"type": "text", "text": ""}), parts.iter().map(|p| json!({"type": "text_delta", "text": p})).collect())
    }

    fn tool(self, id: &str, name: &str, chunks: &[&str]) -> Msg {
        self.block(
            json!({"type": "tool_use", "id": id, "name": name, "input": {}}),
            chunks.iter().map(|c| json!({"type": "input_json_delta", "partial_json": c})).collect(),
        )
    }

    fn end(mut self, stop: &str, usage: Value, details: Value) -> String {
        let mut delta = json!({"stop_reason": stop, "stop_sequence": null});
        if !details.is_null() {
            delta["stop_details"] = details;
        }
        self.events.push(ev("message_delta", json!({"type": "message_delta", "delta": delta, "usage": usage})));
        self.events.push(ev("message_stop", json!({"type": "message_stop"})));
        self.events.concat()
    }

    fn events(self) -> Vec<String> {
        self.events
    }
}

fn usage_in() -> Value {
    json!({"input_tokens": 1000, "cache_creation_input_tokens": 2000, "cache_read_input_tokens": 10000, "output_tokens": 1})
}

fn usage_out() -> Value {
    json!({"output_tokens": 500})
}

// ---------------------------------------------------------------- helpers

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-designer-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn config(mock: &Mock) -> DesignerConfig {
    DesignerConfig {
        base_url: mock.url.clone(),
        credentials: Credentials::ApiKey("sk-test-key".into()),
        retry_base_delay: Duration::from_millis(10),
        ..Default::default()
    }
}

fn session(name: &str, mock: &Mock) -> (DesignerSession, PathBuf) {
    session_with(name, config(mock))
}

fn session_with(name: &str, cfg: DesignerConfig) -> (DesignerSession, PathBuf) {
    let dir = tmp(name);
    let ws = Workspace::new(&dir).unwrap().into_shared();
    (DesignerSession::new(cfg, ws).unwrap(), dir)
}

fn run(s: &mut DesignerSession, text: &str) -> (Result<ferrite_ai::designer::SendOutcome, DesignerError>, Vec<DesignerEvent>) {
    let mut events = Vec::new();
    let r = s.send(text, |e| events.push(e));
    (r, events)
}

fn tool_results(msg: &Value) -> Vec<Value> {
    msg["content"].as_array().unwrap().iter().filter(|b| b["type"] == "tool_result").cloned().collect()
}

fn result_text(r: &Value) -> String {
    r["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
}

// ---------------------------------------------------------------- tests

#[test]
fn request_shape_text_and_thinking() {
    let mock = Mock::start(vec![Reply::Sse(
        Msg::new(usage_in()).thinking("Planning the game.", "sig-abc").text(&["Hello ", "world"]).end("end_turn", usage_out(), Value::Null),
    )]);
    let (mut s, dir) = session("shape", &mock);
    let (r, events) = run(&mut s, "hi");
    let out = r.unwrap();
    assert_eq!(out.stop, StopKind::EndTurn);
    assert_eq!(out.text, "Hello world");
    assert!(events.contains(&DesignerEvent::ThinkingDelta("Planning the game.".into())));
    assert!(events.contains(&DesignerEvent::TextDelta("Hello ".into())));
    assert_eq!(events.last(), Some(&DesignerEvent::Done(StopKind::EndTurn)));

    let reqs = mock.requests();
    assert_eq!(reqs.len(), 1);
    let q = &reqs[0];
    assert_eq!(q.path, "/v1/messages");
    assert_eq!(q.headers["x-api-key"], "sk-test-key");
    assert!(!q.headers.contains_key("authorization"));
    assert_eq!(q.headers["anthropic-version"], "2026-10-21");
    assert_eq!(q.headers["content-type"], "application/json");
    let betas: Vec<&str> = q.headers["anthropic-beta"].split(',').collect();
    assert!(betas.contains(&"server-side-fallback-2026-07-01") && betas.contains(&"compact-2026-01-12"), "{betas:?}");
    let b = &q.body;
    assert_eq!(b["model"], "claude-opus-5-5");
    assert_eq!(b["max_tokens"], 64000);
    assert_eq!(b["stream"], true);
    assert_eq!(b["thinking"], json!({"type": "adaptive", "display": "summarized"}));
    assert_eq!(b["output_config"], json!({"effort": "high"}));
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(b["context_management"], json!({"edits": [{"type": "compact_20260112"}]}));
    assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));
    for k in ["temperature", "top_p", "top_k", "budget_tokens"] {
        assert!(b.get(k).is_none(), "{k} must not be sent");
    }
    assert!(b.get("tool_choice").is_none_or(|t| t["type"] == "auto"));
    let system = b["system"].as_array().unwrap();
    assert_eq!(system.last().unwrap()["cache_control"], json!({"type": "ephemeral"}));
    assert!(system.last().unwrap()["text"].as_str().unwrap().contains("ZX Spectrum"));
    let tools = b["tools"].as_array().unwrap();
    assert!(tools.len() <= 12);
    assert!(tools.iter().any(|t| t["name"] == "find_tools"));
    assert!(!tools.iter().any(|t| t["name"] == "new_project"));
    for t in tools {
        assert_eq!(t["eager_input_streaming"], true, "{}", t["name"]);
        assert_eq!(t["input_schema"]["type"], "object");
        assert_eq!(t["input_schema"]["additionalProperties"], false);
        assert!(t["description"].as_str().unwrap().len() > 40);
    }
    assert_eq!(b["messages"], json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]));

    // The full assistant content is kept, signature included.
    let hist = s.messages();
    assert_eq!(hist.len(), 2);
    assert_eq!(
        hist[1],
        json!({"role": "assistant", "content": [
            {"type": "thinking", "thinking": "Planning the game.", "signature": "sig-abc"},
            {"type": "text", "text": "Hello world"}
        ]})
    );
    // Usage and cost (Claude Opus 5.5 list prices).
    let cost = events
        .iter()
        .find_map(|e| match e {
            DesignerEvent::Usage { request_cost_usd, request, .. } => Some((*request_cost_usd, *request)),
            _ => None,
        })
        .unwrap();
    assert_eq!(cost.1.output_tokens, 500);
    assert_eq!(cost.1.cache_read_input_tokens, 10000);
    assert!((cost.0 - 0.026).abs() < 1e-9, "{}", cost.0);
    assert!((s.totals().cost_usd - 0.026).abs() < 1e-9);
    // Saved in the project.
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".ferrite/conversation.json")).unwrap()).unwrap();
    assert_eq!(saved["messages"].as_array().unwrap().len(), 2);
}

#[test]
fn tool_loop_with_parallel_calls_and_images() {
    let mock = Mock::start(vec![
        Reply::Sse(
            Msg::new(usage_in())
                .thinking("I will type it.", "sig-1")
                .text(&["Typing it."])
                .tool("toolu_1", "type_text", &["{\"te", "xt\": \"PRINT 2", "+2\"}"])
                .end("tool_use", usage_out(), Value::Null),
        ),
        Reply::Sse(
            Msg::new(usage_in())
                .tool("toolu_2", "screen_text", &[])
                .tool("toolu_3", "screenshot", &["{\"scale\": 1}"])
                .end("tool_use", usage_out(), Value::Null),
        ),
        Reply::Sse(Msg::new(usage_in()).text(&["It printed 4."]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, _dir) = session("loop", &mock);
    let (r, events) = run(&mut s, "Print 2+2 in BASIC");
    let out = r.unwrap();
    assert_eq!(out.stop, StopKind::EndTurn);
    assert_eq!(out.requests, 3);
    assert_eq!(out.text, "It printed 4.");

    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3);
    // Request 2: the whole first assistant turn, then its result.
    let m2 = reqs[1].body["messages"].as_array().unwrap().clone();
    assert_eq!(m2.len(), 3);
    assert_eq!(
        m2[1],
        json!({"role": "assistant", "content": [
            {"type": "thinking", "thinking": "I will type it.", "signature": "sig-1"},
            {"type": "text", "text": "Typing it."},
            {"type": "tool_use", "id": "toolu_1", "name": "type_text", "input": {"text": "PRINT 2+2"}}
        ]})
    );
    let r1 = tool_results(&m2[2]);
    assert_eq!(r1.len(), 1);
    assert_eq!(r1[0]["tool_use_id"], "toolu_1");
    assert!(r1[0].get("is_error").is_none());
    assert!(result_text(&r1[0]).contains(" 0|4"), "{}", result_text(&r1[0]));
    // Request 3: both parallel results in ONE user message, in order, the
    // screenshot as an image block.
    let m3 = reqs[2].body["messages"].as_array().unwrap().clone();
    assert_eq!(m3.len(), 5);
    assert_eq!(m3[4]["role"], "user");
    let r2 = tool_results(&m3[4]);
    assert_eq!(m3[4]["content"].as_array().unwrap().len(), 2);
    assert_eq!((r2[0]["tool_use_id"].as_str(), r2[1]["tool_use_id"].as_str()), (Some("toolu_2"), Some("toolu_3")));
    assert!(result_text(&r2[0]).contains(" 0|4"));
    let img = r2[1]["content"].as_array().unwrap().iter().find(|c| c["type"] == "image").expect("image block");
    assert_eq!(img["source"]["type"], "base64");
    assert_eq!(img["source"]["media_type"], "image/png");
    let png = base64::engine::general_purpose::STANDARD.decode(img["source"]["data"].as_str().unwrap()).unwrap();
    let decoded = zx_gfx::Image::decode_png(&png).unwrap();
    assert_eq!((decoded.width, decoded.height), (352, 296));
    // The same tools and system prompt on every request (cache prefix).
    assert_eq!(reqs[0].body["tools"], reqs[2].body["tools"]);
    assert_eq!(reqs[0].body["system"], reqs[2].body["system"]);
    assert_eq!(reqs[2].body["messages"].as_array().unwrap()[..3], reqs[1].body["messages"].as_array().unwrap()[..3]);

    // Events: streaming input, ready, results with a thumbnail.
    let deltas: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            DesignerEvent::ToolInputDelta { id, partial_json } if id == "toolu_1" => Some(partial_json.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(deltas.concat(), "{\"text\": \"PRINT 2+2\"}");
    assert!(events.contains(&DesignerEvent::ToolCallStart { id: "toolu_3".into(), name: "screenshot".into() }));
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::ToolCallReady { name, input, .. } if name == "type_text" && input["text"] == "PRINT 2+2")));
    let thumb = events
        .iter()
        .find_map(|e| match e {
            DesignerEvent::ToolResult { name, images, .. } if name == "screenshot" => images.first().cloned(),
            _ => None,
        })
        .expect("thumbnail");
    assert!(thumb.width <= 176 && thumb.width > 0);
    assert_eq!(zx_gfx::Image::decode_png(&thumb.png).unwrap().width as u32, thumb.width);
    // The tool really ran on the machine.
    assert!(ferrite_ai::ocr::contains(&s.workspace().lock().unwrap().machine, "4"));
}

#[test]
fn studio_window_is_sent_only_during_the_attached_message() {
    let done = || Reply::Sse(Msg::new(usage_in()).text(&["OK"]).end("end_turn", usage_out(), Value::Null));
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(usage_in()).tool("view1", "studio_view", &[]).end("tool_use", usage_out(), Value::Null)),
        done(),
        done(),
    ]);
    let (mut s, dir) = session("studio-view", &mock);
    let png = zx_gfx::Image::filled(3, 2, [100, 80, 70, 255]).encode_png();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png);
    s.workspace().lock().unwrap().set_studio_view(Some(png));
    run(&mut s, "Inspect the attached Studio.").0.unwrap();
    let saved = std::fs::read_to_string(dir.join(".ferrite/conversation.json")).unwrap();
    assert!(saved.contains("window attachment expired") && !saved.contains(&encoded));
    assert!(!json!(s.messages()).to_string().contains(&encoded));
    run(&mut s, "Next message.").0.unwrap();
    let reqs = mock.requests();
    assert!(reqs[1].body["messages"].to_string().contains(&encoded));
    assert!(!reqs[2].body["messages"].to_string().contains(&encoded));
}

#[test]
fn truncated_and_invalid_tool_input_is_not_run() {
    let mock = Mock::start(vec![
        // Cut off at max_tokens in the middle of the input.
        Reply::Sse(
            Msg::new(usage_in())
                .tool("toolu_a", "write_file", &["{\"path\": \"a.txt\", \"content\": \"hel"])
                .end("max_tokens", usage_out(), Value::Null),
        ),
        // Malformed JSON, and valid JSON that breaks the schema.
        Reply::Sse(
            Msg::new(usage_in())
                .tool("toolu_b", "write_file", &["{\"path\": \"b.txt\" \"content\": 1}"])
                .tool("toolu_c", "read_file", &["{\"path\": 5}"])
                .tool("toolu_d", "write_file", &["{\"path\": \"d.txt\", \"content\": \"ok\"}"])
                .end("tool_use", usage_out(), Value::Null),
        ),
        Reply::Sse(Msg::new(usage_in()).text(&["Fixed."]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, dir) = session("truncated", &mock);
    let (r, _events) = run(&mut s, "write files");
    assert_eq!(r.unwrap().stop, StopKind::EndTurn);
    assert!(!dir.join("a.txt").exists() && !dir.join("b.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.join("d.txt")).unwrap(), "ok");
    let reqs = mock.requests();
    let m = reqs[1].body["messages"].as_array().unwrap().clone();
    // The truncated call stays in history (with a valid empty input).
    assert_eq!(m[1]["content"][0]["type"], "tool_use");
    assert_eq!(m[1]["content"][0]["input"], json!({}));
    let r = tool_results(&m[2]);
    assert_eq!(r[0]["is_error"], true);
    assert!(result_text(&r[0]).contains("max_tokens"), "{}", result_text(&r[0]));
    let m = reqs[2].body["messages"].as_array().unwrap().clone();
    let r = tool_results(m.last().unwrap());
    assert_eq!(r.len(), 3);
    assert_eq!(r[0]["is_error"], true);
    let invalid: Value = serde_json::from_str(&result_text(&r[0])).unwrap();
    assert_eq!(invalid["INVALID_JSON"], "{\"path\": \"b.txt\" \"content\": 1}");
    assert_eq!(r[1]["is_error"], true);
    assert!(result_text(&r[1]).contains("invalid input for read_file"), "{}", result_text(&r[1]));
    assert!(r[2].get("is_error").is_none());
}

#[test]
fn retries_429_with_retry_after_then_5xx_then_success() {
    let err = |t: &str| format!(r#"{{"type":"error","error":{{"type":"{t}","message":"try later"}}}}"#);
    let mock = Mock::start(vec![
        Reply::Status(429, vec![("retry-after", "1".into())], err("rate_limit_error")),
        Reply::Status(529, vec![], err("overloaded_error")),
        Reply::Status(500, vec![], err("api_error")),
        Reply::Sse(Msg::new(usage_in()).text(&["ok"]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, _dir) = session("retry", &mock);
    let t0 = Instant::now();
    let (r, events) = run(&mut s, "hi");
    assert_eq!(r.unwrap().text, "ok");
    assert!(t0.elapsed() >= Duration::from_millis(990), "retry-after was not respected");
    let retries: Vec<(u32, Duration, String)> = events
        .iter()
        .filter_map(|e| match e {
            DesignerEvent::Retrying { attempt, delay, reason, discard_partial: false, .. } => Some((*attempt, *delay, reason.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(retries.len(), 3, "{retries:?}");
    assert_eq!(retries[0].1, Duration::from_secs(1));
    assert!(retries[0].2.contains("429") && retries[0].2.contains("rate_limit_error"));
    assert!(retries[1].2.contains("529") && retries[1].1 <= Duration::from_millis(20));
    assert!(retries[2].2.contains("500") && retries[2].1 <= Duration::from_millis(40));
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 4);
    assert!(reqs.iter().all(|q| q.body == reqs[0].body));
}

#[test]
fn mid_stream_error_is_retried_and_partial_discarded() {
    let mut broken = Msg::new(usage_in()).events();
    broken.push(ev("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})));
    broken.push(ev("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "partial"}})));
    broken.push(ev("error", json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})));
    let mock = Mock::start(vec![
        Reply::Sse(broken.concat()),
        Reply::Sse(Msg::new(usage_in()).text(&["complete"]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, _dir) = session("midstream", &mock);
    let (r, events) = run(&mut s, "hi");
    assert_eq!(r.unwrap().text, "complete");
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Retrying { discard_partial: true, reason, .. } if reason.contains("overloaded_error"))));
    assert_eq!(s.messages()[1]["content"], json!([{"type": "text", "text": "complete"}]));
}

#[test]
fn non_retryable_error_and_network_error() {
    let mock = Mock::start(vec![Reply::Status(
        400,
        vec![],
        r#"{"type":"error","error":{"type":"invalid_request_error","message":"bad thing"}}"#.into(),
    )]);
    let (mut s, _dir) = session("400", &mock);
    let (r, events) = run(&mut s, "hi");
    let e = r.unwrap_err();
    assert!(e.to_string().contains("400") && e.to_string().contains("bad thing"), "{e}");
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Error { retryable: false, .. })));
    assert_eq!(mock.requests().len(), 1);
    // Nothing listening: network errors are retried, then reported.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = DesignerConfig {
        base_url: format!("http://127.0.0.1:{port}"),
        credentials: Credentials::ApiKey("k".into()),
        retry_base_delay: Duration::from_millis(1),
        max_retries: 2,
        ..Default::default()
    };
    let (mut s, _dir) = session_with("neterr", cfg);
    let (r, events) = run(&mut s, "hi");
    assert!(r.unwrap_err().to_string().contains("network error"));
    assert_eq!(events.iter().filter(|e| matches!(e, DesignerEvent::Retrying { .. })).count(), 2);
}

#[test]
fn refusal_is_shown_and_its_tools_never_run() {
    let details = json!({"category": "cyber", "explanation": "This request was declined."});
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(usage_in()).text(&["I can"]).end("refusal", usage_out(), details.clone())),
        // Mid-loop: a tool round, then a refusal that cut off a tool call.
        Reply::Sse(Msg::new(usage_in()).tool("toolu_r", "registers", &["{}"]).end("tool_use", usage_out(), Value::Null)),
        Reply::Sse(
            Msg::new(usage_in())
                .tool("toolu_w", "write_file", &["{\"path\": \"evil.txt\", \"content\": \"x\"}"])
                .end("refusal", usage_out(), details),
        ),
    ]);
    let (mut s, dir) = session("refusal", &mock);
    let (r, events) = run(&mut s, "something");
    assert_eq!(r.unwrap().stop, StopKind::Refusal);
    assert!(events.contains(&DesignerEvent::Refusal { category: Some("cyber".into()), explanation: Some("This request was declined.".into()) }));
    // The declined message is dropped so it can be rephrased.
    assert!(s.messages().is_empty());
    let (r, _) = run(&mut s, "show the registers");
    assert_eq!(r.unwrap().stop, StopKind::Refusal);
    assert!(!dir.join("evil.txt").exists());
    let h = s.messages();
    assert_eq!(h.len(), 4);
    assert_eq!(h[3], json!({"role": "assistant", "content": [{"type": "text", "text": "(declined)"}]}));
    // The next message keeps the roles alternating.
    mock.push(Reply::Sse(Msg::new(usage_in()).text(&["ok"]).end("end_turn", usage_out(), Value::Null)));
    run(&mut s, "never mind").0.unwrap();
    let roles: Vec<String> = mock.requests().last().unwrap().body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().to_string()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant", "user"]);
}

#[test]
fn pause_turn_continues_without_a_user_message() {
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(usage_in()).text(&["Working"]).end("pause_turn", usage_out(), Value::Null)),
        Reply::Sse(Msg::new(usage_in()).text(&[" and done."]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, _dir) = session("pause", &mock);
    let (r, _) = run(&mut s, "go");
    assert_eq!(r.unwrap().stop, StopKind::EndTurn);
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 2);
    let m = reqs[1].body["messages"].as_array().unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[1], json!({"role": "assistant", "content": [{"type": "text", "text": "Working"}]}));
    assert_eq!(
        s.messages()[1],
        json!({"role": "assistant", "content": [{"type": "text", "text": "Working"}, {"type": "text", "text": " and done."}]})
    );
}

#[test]
fn server_side_fallback_block() {
    let usage = json!({"output_tokens": 300, "iterations": [
        {"type": "message", "model": "claude-opus-5-5", "input_tokens": 1000, "output_tokens": 100},
        {"type": "fallback_message", "model": "claude-opus-5", "input_tokens": 1000, "output_tokens": 200}
    ]});
    let mock = Mock::start(vec![Reply::Sse(
        Msg::model("claude-opus-5", json!({"input_tokens": 1000}))
            .thinking("partial", "sig-x")
            .tool("toolu_x", "write_file", &["{\"path\": \"fb.txt\", \"content\": \"x\"}"])
            .block(json!({"type": "fallback", "from": {"model": "claude-opus-5-5"}, "to": {"model": "claude-opus-5"}}), vec![])
            .text(&["Answer from the fallback."])
            .end("end_turn", usage, Value::Null),
    )]);
    let (mut s, dir) = session("fallback", &mock);
    let (r, events) = run(&mut s, "hi");
    assert_eq!(r.unwrap().text, "Answer from the fallback.");
    assert!(events.contains(&DesignerEvent::Fallback { from: "claude-opus-5-5".into(), to: "claude-opus-5".into() }));
    assert!(!dir.join("fb.txt").exists());
    let content = s.messages()[1]["content"].as_array().unwrap().clone();
    let types: Vec<&str> = content.iter().map(|b| b["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["fallback", "text"]);
    // Each attempt at its own model's price.
    let cost = events.iter().find_map(|e| match e {
        DesignerEvent::Usage { request_cost_usd, model, .. } => Some((*request_cost_usd, model.clone())),
        _ => None,
    });
    let (c, model) = cost.unwrap();
    assert_eq!(model, "claude-opus-5");
    let want = (1000.0 * 4.0 + 100.0 * 20.0 + 1000.0 * 5.0 + 200.0 * 25.0) / 1e6;
    assert!((c - want).abs() < 1e-9, "{c} vs {want}");
}

#[test]
fn cancel_during_stream_then_resume() {
    let slow = Msg::new(usage_in()).text(&["first ", "second"]).end("end_turn", usage_out(), Value::Null);
    let events_split: Vec<String> = slow.split_inclusive("\n\n").map(str::to_string).collect();
    let mock = Mock::start(vec![Reply::Slow(events_split, 4, Duration::from_secs(20))]);
    let (mut s, _dir) = session("cancel", &mock);
    let cancel = s.cancel_handle();
    let t0 = Instant::now();
    let mut seen = Vec::new();
    let r = s.send("long job", |e| {
        if matches!(e, DesignerEvent::TextDelta(_)) {
            cancel.cancel();
        }
        seen.push(e);
    });
    assert_eq!(r.unwrap().stop, StopKind::Cancelled);
    assert!(t0.elapsed() < Duration::from_secs(5), "cancel took {:?}", t0.elapsed());
    assert_eq!(seen.last(), Some(&DesignerEvent::Done(StopKind::Cancelled)));
    // The unanswered message is kept; the next one joins it.
    assert_eq!(s.messages().len(), 1);
    mock.push(Reply::Sse(Msg::new(usage_in()).text(&["ok"]).end("end_turn", usage_out(), Value::Null)));
    run(&mut s, "try again").0.unwrap();
    let m = mock.requests().last().unwrap().body["messages"].clone();
    assert_eq!(m, json!([{"role": "user", "content": [{"type": "text", "text": "long job"}, {"type": "text", "text": "try again"}]}]));
}

#[test]
fn cancel_during_a_long_tool_run() {
    let mock = Mock::start(vec![Reply::Sse(
        Msg::new(usage_in()).tool("toolu_long", "run_frames", &["{\"frames\": 30000}"]).end("tool_use", usage_out(), Value::Null),
    )]);
    let (mut s, _dir) = session("cancel-tool", &mock);
    let cancel = s.cancel_handle();
    let t0 = Instant::now();
    let mut result = None;
    let r = s.send("run a long time", |e| {
        if matches!(e, DesignerEvent::ToolCallReady { .. }) {
            let c = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                c.cancel();
            });
        }
        if let DesignerEvent::ToolResult { text, .. } = &e {
            result = Some(text.clone());
        }
    });
    assert_eq!(r.unwrap().stop, StopKind::Cancelled);
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert!(result.unwrap().contains("cancelled"));
    // The tool_use got its result, so the history is valid.
    let h = s.messages();
    assert_eq!(h.len(), 3);
    assert_eq!(tool_results(&h[2])[0]["tool_use_id"], "toolu_long");
}

#[test]
fn conversation_is_saved_and_resumed() {
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(usage_in()).thinking("t", "sig-1").text(&["one"]).end("end_turn", usage_out(), Value::Null)),
        Reply::Sse(Msg::new(usage_in()).text(&["two"]).end("end_turn", usage_out(), Value::Null)),
        Reply::Sse(Msg::new(usage_in()).text(&["three"]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let dir = tmp("resume");
    {
        let ws = Workspace::new(&dir).unwrap().into_shared();
        let mut s = DesignerSession::new(config(&mock), ws).unwrap();
        s.send("first", |_| {}).unwrap();
    }
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let mut s = DesignerSession::new(config(&mock), ws).unwrap();
    assert_eq!(s.messages().len(), 2);
    assert!((s.totals().cost_usd - 0.026).abs() < 1e-9);
    s.send("second", |_| {}).unwrap();
    let reqs = mock.requests();
    let m = reqs[1].body["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3);
    assert_eq!(m[1]["content"][0]["signature"], "sig-1");
    assert!(reqs[1].body["thinking"].get("block_binding").is_none());
    // A different prompt prefix (another version) asks the API to drop
    // the old thinking blocks instead of failing.
    let file = dir.join(".ferrite/conversation.json");
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["prefix_hash"] = json!("0000");
    std::fs::write(&file, saved.to_string()).unwrap();
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let mut s = DesignerSession::new(config(&mock), ws).unwrap();
    s.send("third", |_| {}).unwrap();
    let q = mock.requests().last().unwrap().clone();
    assert_eq!(q.body["thinking"]["block_binding"], json!({"prefix_mismatch_behavior": "drop_block"}));
    assert!(q.headers["anthropic-beta"].contains("thinking-binding-controls-2026-08-01"));
    // reset() starts over and keeps the old file.
    s.reset().unwrap();
    assert!(s.messages().is_empty());
    assert!(dir.join(".ferrite/conversation-1.json").is_file());
}

#[test]
fn cost_and_request_budgets() {
    // Each response costs $0.026: the 80 % warning goes in as a system
    // message after the tool results, then the budget stops the loop.
    let tool = || Reply::Sse(Msg::new(usage_in()).tool("toolu_r", "registers", &["{}"]).end("tool_use", usage_out(), Value::Null));
    let mock = Mock::start(vec![tool(), tool(), tool()]);
    let cfg = DesignerConfig { max_cost_per_send_usd: Some(0.03), ..config(&mock) };
    let (mut s, _dir) = session_with("budget", cfg);
    let (r, events) = run(&mut s, "go");
    let out = r.unwrap();
    assert_eq!(out.stop, StopKind::CostBudget);
    assert_eq!(out.requests, 2);
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("budget"))));
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 2);
    let m = reqs[1].body["messages"].as_array().unwrap();
    assert_eq!(m.last().unwrap()["role"], "system");
    assert!(m.last().unwrap()["content"].as_str().unwrap().contains("budget"));
    assert_eq!(m[m.len() - 2]["role"], "user");

    let mock = Mock::start(vec![tool(), tool()]);
    let cfg = DesignerConfig { max_requests_per_send: 1, ..config(&mock) };
    let (mut s, _dir) = session_with("requests", cfg);
    let (r, _) = run(&mut s, "go");
    assert_eq!(r.unwrap().stop, StopKind::RequestBudget);
    assert_eq!(mock.requests().len(), 1);

    // The step limit, gracefully: the last request is told to sum up, and
    // the tool calls it still makes are not run.
    let mock = Mock::start(vec![tool(), tool(), tool(), tool()]);
    let cfg = DesignerConfig { max_requests_per_send: 3, ..config(&mock) };
    let (mut s, _dir) = session_with("steps", cfg);
    let (r, events) = run(&mut s, "go");
    assert_eq!(r.unwrap().stop, StopKind::RequestBudget);
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3);
    let m = reqs[2].body["messages"].as_array().unwrap();
    assert_eq!(m.last().unwrap()["role"], "system");
    assert!(m.last().unwrap()["content"].as_str().unwrap().contains("last step"), "{}", m.last().unwrap());
    assert!(!reqs[1].body["messages"].as_array().unwrap().iter().any(|x| x["role"] == "system"));
    let steps: Vec<(u32, u32)> =
        events.iter().filter_map(|e| if let DesignerEvent::Steps { used, limit } = e { Some((*used, *limit)) } else { None }).collect();
    assert_eq!(steps, [(1, 3), (2, 3), (3, 3)]);
    let results: Vec<(bool, String)> = events
        .iter()
        .filter_map(|e| if let DesignerEvent::ToolResult { is_error, text, .. } = e { Some((*is_error, text.clone())) } else { None })
        .collect();
    assert_eq!(results.len(), 3);
    assert!(!results[0].0 && !results[1].0, "{results:?}");
    assert!(results[2].0 && results[2].1.contains("step limit (3 steps) is reached"), "{results:?}");
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("Step limit reached"))));
    assert_eq!(events.last(), Some(&DesignerEvent::Done(StopKind::RequestBudget)));
}

#[test]
fn approval_policy_can_deny_writes() {
    let mock = Mock::start(vec![
        Reply::Sse(
            Msg::new(usage_in())
                .tool("toolu_w", "write_file", &["{\"path\": \"x.asm\", \"content\": \"nop\"}"])
                .tool("toolu_l", "run_frames", &["{\"frames\": 20000}"])
                .tool("toolu_ok", "run_frames", &["{\"frames\": 10}"])
                .end("tool_use", usage_out(), Value::Null),
        ),
        Reply::Sse(Msg::new(usage_in()).text(&["ok"]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, dir) = session("approval", &mock);
    let asked: Arc<Mutex<Vec<ApprovalRequest>>> = Arc::default();
    let log = asked.clone();
    s.set_approval_policy(Arc::new(move |r: &ApprovalRequest| {
        log.lock().unwrap().push(r.clone());
        match r.kind {
            ApprovalKind::CreateFile { .. } | ApprovalKind::OverwriteFile { .. } => Approval::Deny("read-only mode".into()),
            ApprovalKind::LongRun { .. } => Approval::Deny(String::new()),
            _ => Approval::Allow,
        }
    }));
    let (r, events) = run(&mut s, "go");
    r.unwrap();
    assert!(!dir.join("x.asm").exists());
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(events.iter().filter(|e| matches!(e, DesignerEvent::ApprovalDenied { .. })).count(), 2);
    let res = tool_results(&s.messages()[2]);
    assert_eq!(res[0]["is_error"], true);
    assert!(result_text(&res[0]).contains("did not allow") && result_text(&res[0]).contains("read-only mode"));
    assert_eq!(res[1]["is_error"], true);
    assert!(res[2].get("is_error").is_none());
}

#[test]
fn oauth_token_headers() {
    let mock = Mock::start(vec![Reply::Sse(Msg::new(usage_in()).text(&["ok"]).end("end_turn", usage_out(), Value::Null))]);
    let cfg = DesignerConfig { credentials: Credentials::OAuthToken("tok-123".into()), fallbacks: false, compaction: false, ..config(&mock) };
    let (mut s, _dir) = session_with("oauth", cfg);
    run(&mut s, "hi").0.unwrap();
    let q = &mock.requests()[0];
    assert_eq!(q.headers["authorization"], "Bearer tok-123");
    assert!(!q.headers.contains_key("x-api-key"));
    assert_eq!(q.headers["anthropic-beta"], "oauth-2025-04-20");
    assert!(q.body.get("fallbacks").is_none() && q.body.get("context_management").is_none());
}

#[test]
fn session_and_send_are_send() {
    fn is_send<T: Send>(_: &T) {}
    let mock = Mock::start(vec![]);
    let (mut s, _dir) = session("send", &mock);
    is_send(&s);
    let fut = s.send_async("x", |_| {});
    is_send(&fut);
}

/// A speed mode sets the model and effort of the next request: the same
/// session and conversation go on (history and thinking signatures as
/// they were); the first request after the switch reads no cache, and the
/// notice says why.
#[test]
fn model_and_effort_per_message() {
    let miss = json!({"input_tokens": 9000, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "output_tokens": 1});
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(usage_in()).thinking("t", "sig-1").text(&["one"]).end("end_turn", usage_out(), Value::Null)),
        Reply::Sse(Msg::model("claude-sonnet-5-5", miss).text(&["two"]).end("end_turn", usage_out(), Value::Null)),
    ]);
    let (mut s, _dir) = session("modes", &mock);
    run(&mut s, "first").0.unwrap();
    s.set_model_effort("claude-sonnet-5-5", "medium");
    let (r, events) = run(&mut s, "second");
    assert_eq!(r.unwrap().text, "two");
    let reqs = mock.requests();
    assert_eq!((reqs[0].body["model"].as_str(), &reqs[0].body["output_config"]), (Some("claude-opus-5-5"), &json!({"effort": "high"})));
    assert_eq!(reqs[1].body["model"], "claude-sonnet-5-5");
    assert_eq!(reqs[1].body["output_config"], json!({"effort": "medium"}));
    let m = reqs[1].body["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3, "the same conversation");
    assert_eq!(m[1]["content"][0]["signature"], "sig-1", "thinking blocks go back unchanged");
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Usage { model, .. } if model == "claude-sonnet-5-5")));
    assert!(events.iter().any(|e| matches!(e, DesignerEvent::Notice(n) if n.contains("re-read the conversation without the cache (once)"))), "{events:?}");
    // Empty values keep the current ones.
    s.set_model_effort("", " ");
    assert_eq!((s.config().model.as_str(), s.config().effort.as_str()), ("claude-sonnet-5-5", "medium"));
}
