//! S8 (docs/studio/S8.md): the AI puts the crash walk-back into words. A
//! local mock of the Messages API replays recorded answers: the model
//! runs the program, calls explain_crash and answers; the walk-back's
//! findings are what it is given. No request leaves the machine.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrite_ai::Workspace;
use ferrite_ai::designer::{Credentials, DesignerConfig, DesignerSession, StopKind};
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


const IMBALANCE: &str = include_str!("../../zx-crash/tests/fixtures/imbalance.asm");

#[test]
fn the_model_explains_the_walk_back_it_is_given() {
    let answer = "draw_bar crashed because PUSH HL at imbalance.asm:22 is never popped, so its RET jumps to $4800.";
    let mock = Mock::start(vec![
        Reply::Sse(Msg::new(json!({"input_tokens": 10, "output_tokens": 1})).tool("t1", "run_frames", &[r#"{"frames": 200}"#]).end("tool_use", json!({"output_tokens": 5}), Value::Null)),
        Reply::Sse(Msg::new(json!({"input_tokens": 10, "output_tokens": 1})).tool("t2", "explain_crash", &["{}"]).end("tool_use", json!({"output_tokens": 5}), Value::Null)),
        Reply::Sse(Msg::new(json!({"input_tokens": 10, "output_tokens": 1})).text(&[answer]).end("end_turn", json!({"output_tokens": 30}), Value::Null)),
    ]);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-s8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("imbalance.asm"), IMBALANCE).unwrap();
    let mut ws = Workspace::new(&dir).unwrap();
    let b = zxc::build_asm(&[zxc::SourceFile::new("imbalance.asm", IMBALANCE)], &zxc::Options::default()).unwrap();
    for _ in 0..150 {
        ws.machine.run_frame();
    }
    for (a, bytes) in b.image() {
        for (i, x) in bytes.iter().enumerate() {
            ws.machine.poke(a + i as u16, *x);
        }
    }
    ws.machine.cpu_mut().sp = 0xBFF0;
    ws.machine.cpu_mut().pc = b.entry;
    ws.build.debug = Some(Arc::new(b.debug.clone()));
    ws.build.symbols = b.assembly.symbols.clone();
    let cfg = DesignerConfig {
        base_url: mock.url.clone(),
        credentials: Credentials::ApiKey("sk-test-key".into()),
        retry_base_delay: Duration::from_millis(10),
        ..Default::default()
    };
    let mut s = DesignerSession::new(cfg, ws.into_shared()).unwrap();
    let out = s.send("Why did it crash?", |_| {}).unwrap();
    assert_eq!(out.stop, StopKind::EndTurn);
    assert_eq!(out.text, answer);
    // What the model was given: the deterministic findings.
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3);
    let msgs = reqs[2].body["messages"].as_array().unwrap();
    let last = msgs.last().unwrap();
    let result: String = last["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "tool_result")
        .flat_map(|r| r["content"].as_array().cloned().unwrap_or_default())
        .filter_map(|c| c["text"].as_str().map(str::to_string))
        .collect();
    assert!(result.contains("cause: StackImbalance"), "{result}");
    assert!(result.contains("culprit line: imbalance.asm:22"), "{result}");
    let _ = std::fs::remove_dir_all(&dir);
}
