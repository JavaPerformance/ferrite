//! One streamed Messages API request: send, parse the SSE stream, assemble
//! the content blocks exactly as the API sent them (thinking text and
//! signatures, tool_use input from `input_json_delta` fragments), and
//! report deltas as they arrive.

use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use super::pricing::Usage;
use super::sse::SseParser;

/// What a tool_use block's streamed input turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolInput {
    /// Complete, valid JSON object.
    Valid(Value),
    /// Not parseable (cut off at max_tokens, or malformed): the raw text.
    Invalid(String),
}

/// An assembled response.
#[derive(Clone, Debug, Default)]
pub struct Streamed {
    pub id: String,
    pub model: String,
    pub content: Vec<Value>,
    /// Per content index: the tool input state (tool_use blocks only).
    pub tool_inputs: Vec<Option<ToolInput>>,
    pub stop_reason: Option<String>,
    pub stop_details: Option<Value>,
    pub usage: Usage,
    pub iterations: Vec<Value>,
    pub complete: bool,
}

/// Live deltas for the UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    BlockStart { index: usize, block: Value },
    Text(String),
    Thinking(String),
    ToolInput { id: String, partial_json: String },
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// An HTTP error status before the stream started.
    Http { status: u16, retry_after: Option<Duration>, error_type: Option<String>, message: String },
    /// Connection, TLS, timeout...
    Network(String),
    /// The stream broke off or sent an `error` event.
    Stream { error_type: Option<String>, message: String },
    Cancelled,
}

impl CallError {
    pub fn retryable(&self) -> bool {
        match self {
            CallError::Http { status, .. } => matches!(status, 408 | 409 | 429 | 500..=599),
            CallError::Network(_) => true,
            CallError::Stream { error_type, .. } => {
                // Overloaded / api_error mid-stream are worth another try;
                // an invalid request is not.
                !matches!(error_type.as_deref(), Some("invalid_request_error" | "authentication_error" | "permission_error" | "billing_error"))
            }
            CallError::Cancelled => false,
        }
    }

    pub fn message(&self) -> String {
        match self {
            CallError::Http { status, error_type, message, .. } => {
                format!("HTTP {status}{}: {message}", error_type.as_ref().map(|t| format!(" {t}")).unwrap_or_default())
            }
            CallError::Network(m) => format!("network error: {m}"),
            CallError::Stream { error_type, message } => {
                format!("stream error{}: {message}", error_type.as_ref().map(|t| format!(" ({t})")).unwrap_or_default())
            }
            CallError::Cancelled => "cancelled".into(),
        }
    }
}

pub(super) fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<f64>().ok());
    if let Some(ms) = get("retry-after-ms") {
        return Some(Duration::from_secs_f64((ms / 1000.0).max(0.0)));
    }
    get("retry-after").map(|s| Duration::from_secs_f64(s.max(0.0)))
}

fn api_error(body: &str) -> (Option<String>, String) {
    match serde_json::from_str::<Value>(body) {
        Ok(v) => {
            let e = v.get("error").unwrap_or(&v);
            (
                e.get("type").and_then(Value::as_str).map(str::to_string),
                e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| body.chars().take(500).collect()),
            )
        }
        Err(_) => (None, body.chars().take(500).collect()),
    }
}

/// Append string fields of a delta to the block (generic merge for block
/// types this code does not know, e.g. compaction).
fn merge_delta(block: &mut Value, delta: &Map<String, Value>) {
    let Some(obj) = block.as_object_mut() else { return };
    for (k, v) in delta {
        if k == "type" {
            continue;
        }
        match (obj.get_mut(k), v) {
            (Some(Value::String(s)), Value::String(add)) => s.push_str(add),
            (_, v) => {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Send one request and assemble the streamed response. `cancel` resolves
/// when the user cancels.
pub async fn stream_once(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    body: &Value,
    cancel: impl std::future::Future<Output = ()>,
    on_delta: &mut (dyn FnMut(Delta) + Send),
) -> Result<Streamed, CallError> {
    tokio::pin!(cancel);
    let mut req = client.post(url).json(body);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = tokio::select! {
        r = req.send() => r.map_err(|e| CallError::Network(e.to_string()))?,
        _ = &mut cancel => return Err(CallError::Cancelled),
    };
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let ra = retry_after(resp.headers());
        let text = tokio::select! {
            t = resp.text() => t.unwrap_or_default(),
            _ = &mut cancel => return Err(CallError::Cancelled),
        };
        let (error_type, message) = api_error(&text);
        return Err(CallError::Http { status, retry_after: ra, error_type, message });
    }
    let mut stream = resp.bytes_stream();
    let mut sse = SseParser::default();
    let mut msg = Streamed::default();
    let mut partial: Vec<String> = Vec::new();
    loop {
        let chunk = tokio::select! {
            c = stream.next() => c,
            _ = &mut cancel => return Err(CallError::Cancelled),
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk.map_err(|e| CallError::Stream { error_type: None, message: e.to_string() })?;
        for ev in sse.feed(&chunk) {
            let Ok(data) = serde_json::from_str::<Value>(&ev.data) else {
                continue;
            };
            let kind = data.get("type").and_then(Value::as_str).unwrap_or(&ev.event).to_string();
            match kind.as_str() {
                "message_start" => {
                    let m = &data["message"];
                    msg.id = m["id"].as_str().unwrap_or_default().to_string();
                    msg.model = m["model"].as_str().unwrap_or_default().to_string();
                    msg.usage = Usage::from_json(&m["usage"]);
                }
                "content_block_start" => {
                    let index = data["index"].as_u64().unwrap_or(msg.content.len() as u64) as usize;
                    let mut block = data["content_block"].clone();
                    if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                        // The input arrives as JSON fragments; start empty.
                        block["input"] = json!({});
                    }
                    while msg.content.len() <= index {
                        msg.content.push(Value::Null);
                        msg.tool_inputs.push(None);
                        partial.push(String::new());
                    }
                    on_delta(Delta::BlockStart { index, block: block.clone() });
                    msg.content[index] = block;
                }
                "content_block_delta" => {
                    let index = data["index"].as_u64().unwrap_or(0) as usize;
                    let Some(block) = msg.content.get_mut(index) else { continue };
                    let delta = data["delta"].as_object().cloned().unwrap_or_default();
                    match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text_delta" => {
                            let t = delta.get("text").and_then(Value::as_str).unwrap_or("");
                            if let Some(Value::String(s)) = block.get_mut("text") {
                                s.push_str(t);
                            } else {
                                block["text"] = json!(t);
                            }
                            on_delta(Delta::Text(t.to_string()));
                        }
                        "thinking_delta" => {
                            let t = delta.get("thinking").and_then(Value::as_str).unwrap_or("");
                            if let Some(Value::String(s)) = block.get_mut("thinking") {
                                s.push_str(t);
                            } else {
                                block["thinking"] = json!(t);
                            }
                            on_delta(Delta::Thinking(t.to_string()));
                        }
                        "signature_delta" => {
                            let t = delta.get("signature").and_then(Value::as_str).unwrap_or("");
                            if let Some(Value::String(s)) = block.get_mut("signature") {
                                s.push_str(t);
                            } else {
                                block["signature"] = json!(t);
                            }
                        }
                        "input_json_delta" => {
                            let t = delta.get("partial_json").and_then(Value::as_str).unwrap_or("");
                            partial[index].push_str(t);
                            let id = block.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            on_delta(Delta::ToolInput { id, partial_json: t.to_string() });
                        }
                        _ => merge_delta(block, &delta),
                    }
                }
                "content_block_stop" => {
                    let index = data["index"].as_u64().unwrap_or(0) as usize;
                    finish_tool_input(&mut msg, &partial, index);
                }
                "message_delta" => {
                    if let Some(r) = data["delta"].get("stop_reason").and_then(Value::as_str) {
                        msg.stop_reason = Some(r.to_string());
                    }
                    if let Some(d) = data["delta"].get("stop_details").filter(|d| !d.is_null()) {
                        msg.stop_details = Some(d.clone());
                    }
                    if let Some(u) = data.get("usage") {
                        msg.usage.merge_json(u);
                        if let Some(Value::Array(it)) = u.get("iterations") {
                            msg.iterations = it.clone();
                        }
                    }
                }
                "message_stop" => {
                    msg.complete = true;
                }
                "error" => {
                    let e = &data["error"];
                    return Err(CallError::Stream {
                        error_type: e.get("type").and_then(Value::as_str).map(str::to_string),
                        message: e.get("message").and_then(Value::as_str).unwrap_or("error event").to_string(),
                    });
                }
                _ => {} // ping and future event types
            }
        }
    }
    if !msg.complete {
        return Err(CallError::Stream { error_type: None, message: "the stream ended before message_stop".into() });
    }
    // Blocks that never got content_block_stop (should not happen).
    for i in 0..msg.content.len() {
        if msg.tool_inputs[i].is_none() {
            finish_tool_input(&mut msg, &partial, i);
        }
    }
    let (content, inputs): (Vec<Value>, Vec<Option<ToolInput>>) =
        msg.content.drain(..).zip(msg.tool_inputs.drain(..)).filter(|(b, _)| !b.is_null()).unzip();
    msg.content = content;
    msg.tool_inputs = inputs;
    Ok(msg)
}

/// Parse a tool_use block's accumulated input strictly (an empty input is
/// `{}`) and store it in the block.
fn finish_tool_input(msg: &mut Streamed, partial: &[String], index: usize) {
    let Some(block) = msg.content.get_mut(index) else { return };
    if block.get("type").and_then(Value::as_str) != Some("tool_use") || msg.tool_inputs[index].is_some() {
        return;
    }
    let raw = partial[index].trim();
    let state = if raw.is_empty() {
        ToolInput::Valid(json!({}))
    } else {
        match serde_json::from_str::<Value>(raw) {
            Ok(v) if v.is_object() => ToolInput::Valid(v),
            _ => ToolInput::Invalid(partial[index].clone()),
        }
    };
    if let ToolInput::Valid(v) = &state {
        block["input"] = v.clone();
    }
    msg.tool_inputs[index] = Some(state);
}
