//! Chat Completions transport. Ferrite retains ownership of tool execution.
use super::{
    api::{CallError, Delta, Streamed, ToolInput},
    pricing::Usage,
    prompt,
};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatProtocol {
    Compatible,
    Local,
    Ollama,
}

fn invalid(message: impl Into<String>) -> CallError {
    CallError::Http {
        status: 422,
        retry_after: None,
        error_type: None,
        message: message.into(),
    }
}

fn image_part(block: &Value) -> Value {
    json!({"type":"image_url","image_url":{"url":format!("data:image/png;base64,{}",block["source"]["data"].as_str().unwrap_or(""))}})
}

fn messages(history: &[Value], vision: bool) -> Vec<Value> {
    let mut out = vec![json!({"role":"system","content":prompt::SYSTEM_PROMPT})];
    let mut pending = Vec::<String>::new();
    for message in history {
        let role = message["role"].as_str().unwrap_or("user");
        let blocks = message["content"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut parts = Vec::new();
        let mut calls = Vec::new();
        if let Some(s) = message["content"].as_str() {
            parts.push(json!({"type":"text","text":s}));
        }
        for block in blocks {
            match block["type"].as_str() {
                Some("tool_use") if role == "assistant" => {
                    calls.push(json!({"id":block["id"],"type":"function","function":{"name":block["name"],"arguments":block["input"].to_string()}}));
                }
                Some("tool_result") => {
                    let id = block["tool_use_id"].as_str().unwrap_or_default();
                    let Some(index) = pending.iter().position(|p| p == id) else {
                        continue;
                    };
                    pending.remove(index);
                    let mut text = Vec::new();
                    if block["is_error"] == true {
                        text.push("Tool error".to_owned());
                    }
                    for part in block["content"].as_array().into_iter().flatten() {
                        if part["type"] == "image" {
                            if vision {
                                parts.push(json!({"type":"text","text":format!("Image from tool call {id}:")}));
                                parts.push(image_part(part));
                            } else {
                                text.push("Image withheld in text-only mode. Use screen_text or read the relevant project state.".into());
                            }
                        } else if let Some(t) = part["text"].as_str() {
                            text.push(t.into());
                        }
                    }
                    if text.is_empty() {
                        text.push("Tool completed.".into());
                    }
                    out.push(json!({"role":"tool","tool_call_id":id,"content":text.join("\n")}));
                }
                Some("text") => parts.push(json!({"type":"text","text":block["text"]})),
                Some("image") if vision => parts.push(image_part(block)),
                _ => {}
            }
        }
        // An interrupted turn can be saved between the request and its tool results.
        for id in pending.drain(..) {
            out.push(json!({"role":"tool","tool_call_id":id,"content":"No result was recorded before the turn was interrupted."}));
        }
        if parts.is_empty() && calls.is_empty() {
            continue;
        }
        let content = if parts.iter().all(|p| p["type"] == "text") {
            Value::String(
                parts
                    .iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            Value::Array(parts)
        };
        let mut item = json!({"role":role,"content":content});
        if !calls.is_empty() {
            pending.extend(
                calls
                    .iter()
                    .filter_map(|c| c["id"].as_str().map(str::to_owned)),
            );
            item["tool_calls"] = calls.into();
        }
        out.push(item);
    }
    for id in pending {
        out.push(json!({"role":"tool","tool_call_id":id,"content":"No result was recorded before the turn was interrupted."}));
    }
    out
}

pub(super) fn body(
    model: &str,
    history: &[Value],
    tools: &[Value],
    images: bool,
    tokens: u32,
    openai: bool,
) -> Value {
    let tools: Vec<_> = tools
        .iter()
        .map(|t| {
            json!({"type":"function","function":{
                "name":t["name"],"description":t["description"],"parameters":t["input_schema"]
            }})
        })
        .collect();
    let mut request =
        json!({"model":model,"messages":messages(history,images),"tools":tools,"stream":false});
    request[if openai {
        "max_completion_tokens"
    } else {
        "max_tokens"
    }] = tokens.into();
    request
}

fn response(reply: &Value) -> Result<Streamed, CallError> {
    let choice = &reply["choices"][0];
    let message = &choice["message"];
    let stop = match choice["finish_reason"].as_str() {
        Some("length") => "max_tokens",
        Some("content_filter") => "refusal",
        Some("stop" | "tool_calls") if message["refusal"].is_string() => "refusal",
        Some("stop" | "tool_calls")
            if message["tool_calls"]
                .as_array()
                .is_some_and(|a| !a.is_empty()) =>
        {
            "tool_use"
        }
        Some("stop") => "end_turn",
        _ => {
            return Err(invalid(
                "The server returned an incomplete or unsupported chat response. Choose a model with function calling.",
            ));
        }
    };
    let usage = &reply["usage"];
    let mut result = Streamed {
        complete: true,
        stop_reason: Some(stop.into()),
        model: reply["model"].as_str().unwrap_or_default().into(),
        usage: Usage {
            input_tokens: usage["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: usage["completion_tokens"].as_u64().unwrap_or(0),
            ..Default::default()
        },
        ..Default::default()
    };
    if let Some(text) = message["content"].as_str().filter(|s| !s.is_empty()) {
        result.content.push(json!({"type":"text","text":text}));
        result.tool_inputs.push(None);
    }
    if stop == "refusal" {
        result.stop_details = Some(json!({"explanation":message["refusal"]}));
    }
    if stop == "tool_use" {
        let mut ids = HashSet::new();
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            let id = call["id"]
                .as_str()
                .filter(|s| !s.is_empty() && ids.insert(*s))
                .ok_or_else(|| invalid("Missing or repeated tool call ID"))?;
            let name = call["function"]["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| invalid("Missing tool name"))?;
            let raw = call["function"]["arguments"].as_str().unwrap_or("");
            let parsed = serde_json::from_str::<Value>(raw)
                .ok()
                .filter(Value::is_object);
            result.content.push(json!({"type":"tool_use","id":id,"name":name,"input":parsed.as_ref().cloned().unwrap_or_else(||json!({}))}));
            result.tool_inputs.push(Some(
                parsed.map_or_else(|| ToolInput::Invalid(raw.to_owned()), ToolInput::Valid),
            ));
        }
    }
    if stop == "end_turn" && result.content.is_empty() {
        return Err(invalid("The model returned no reply or function calls."));
    }
    Ok(result)
}

async fn read_json(mut resp: reqwest::Response) -> Result<Value, CallError> {
    let status = resp.status();
    if !status.is_success() {
        let retry_after = super::api::retry_after(resp.headers());
        return Err(CallError::Http {
            status: status.as_u16(),
            retry_after,
            error_type: None,
            message: match status.as_u16() {
                400 | 422 => "Check model access, tool support, image support and context size.",
                404 => "Model or endpoint not found. Check the model ID and server port.",
                429 => "Quota or rate limit reached.",
                _ => "Model endpoint rejected the request.",
            }
            .into(),
        });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| CallError::Network(e.without_url().to_string()))?
    {
        if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(invalid("Model response exceeds 8 MiB"));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| invalid("Expected a JSON response from the model server"))
}

fn check_ollama(model: &str, info: &Value, vision: bool) -> Result<(), CallError> {
    if model.ends_with(":cloud")
        || model.ends_with("-cloud")
        || info["model_info"].as_object().is_none_or(|m| m.is_empty())
        || ["remote_model", "remote_host"]
            .iter()
            .any(|k| info[k].as_str().is_some_and(|s| !s.is_empty()))
    {
        return Err(invalid(
            "Select a downloaded Ollama model. Cloud-backed aliases cannot be used on the local route.",
        ));
    }
    let caps = info["capabilities"].as_array();
    if !caps.is_some_and(|c| c.iter().any(|s| s == "tools")) {
        return Err(invalid(
            "This Ollama model does not advertise tool calling. Choose a tool-capable model.",
        ));
    }
    if vision && !caps.is_some_and(|c| c.iter().any(|s| s == "vision")) {
        return Err(invalid(
            "This Ollama model is text-only. Turn off model image input or choose a vision model.",
        ));
    }
    Ok(())
}

pub(super) async fn call(
    client: &reqwest::Client,
    config: &super::DesignerConfig,
    body: &Value,
    cancel: impl std::future::Future<Output = ()>,
    emit: &mut (dyn FnMut(Delta) + Send),
) -> Result<Streamed, CallError> {
    let base = config.base_url.trim_end_matches('/');
    let connection_error = |error: reqwest::Error| {
        if matches!(
            config.chat,
            Some(ChatProtocol::Local | ChatProtocol::Ollama)
        ) && error.is_connect()
        {
            CallError::Network(format!(
                "Cannot reach {base}. Start the local model server and check its port."
            ))
        } else {
            CallError::Network(error.without_url().to_string())
        }
    };
    let work = async {
        if config.chat == Some(ChatProtocol::Ollama) {
            let server = base
                .strip_suffix("/v1")
                .ok_or_else(|| invalid("Expected an Ollama /v1 endpoint"))?;
            let req = client
                .post(format!("{server}/api/show"))
                .json(&json!({"model":config.model}));
            let info = read_json(req.send().await.map_err(connection_error)?).await?;
            check_ollama(&config.model, &info, config.model_images)?;
        }
        let mut req = client.post(format!("{base}/chat/completions")).json(body);
        if config.chat == Some(ChatProtocol::Compatible)
            && let super::Credentials::ApiKey(key) = &config.credentials
        {
            req = req.bearer_auth(key);
        }
        let reply = read_json(req.send().await.map_err(connection_error)?).await?;
        response(&reply)
    };
    let msg = tokio::select! {r=work=>r?, _=cancel=>return Err(CallError::Cancelled)};
    for (i, b) in msg.content.iter().enumerate() {
        if b["type"] == "text" {
            emit(Delta::Text(b["text"].as_str().unwrap_or_default().into()));
        } else {
            emit(Delta::BlockStart {
                index: i,
                block: b.clone(),
            });
        }
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Workspace,
        designer::{Approval, DesignerConfig, DesignerSession},
    };
    use std::sync::Arc;

    fn completion(calls: Value, stop: &str) -> Value {
        json!({"model":"test-local","choices":[{"message":{"role":"assistant","tool_calls":calls},"finish_reason":stop}],
            "usage":{"prompt_tokens":11,"completion_tokens":7}})
    }
    fn call(id: &str, name: &str, args: &str) -> Value {
        json!({"id":id,"type":"function","function":{"name":name,"arguments":args}})
    }

    #[tokio::test]
    async fn local_model_turn_serves_the_manual_and_obeys_edit_approval() {
        let dir = std::env::temp_dir().join(format!("ferrite-chat-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = DesignerConfig {
            chat: Some(ChatProtocol::Ollama),
            base_url: "http://127.0.0.1:11434/v1".into(),
            ..Default::default()
        };
        let ws = Workspace::new(&dir).unwrap().into_shared();
        let mut session = DesignerSession::new(config.clone(), ws.clone()).unwrap();
        session.set_approval_policy(Arc::new(|r: &crate::tools::ApprovalRequest| {
            assert_eq!(r.tool, "write_file");
            Approval::Deny("Keep my project".into())
        }));
        let parsed = response(&completion(
            json!([
                call(
                    "manual",
                    "read_manual",
                    r#"{"topic":"studio","line_count":3}"#
                ),
                call(
                    "edit",
                    "use_tool",
                    r#"{"name":"write_file","arguments":{"path":"proposal.asm","content":"nop"}}"#
                )
            ]),
            "tool_calls",
        ))
        .unwrap();
        assert_eq!(
            (parsed.usage.input_tokens, parsed.usage.output_tokens),
            (11, 7)
        );
        let calls = parsed
            .content
            .iter()
            .zip(parsed.tool_inputs)
            .map(|(b, i)| {
                (
                    b["id"].as_str().unwrap().into(),
                    b["name"].as_str().unwrap().into(),
                    i.unwrap(),
                )
            })
            .collect();
        let results = session.run_tools(calls, None, &mut |_| {}).await;
        session.messages = vec![
            json!({"role":"user","content":"Explain this project."}),
            json!({"role":"assistant","content":parsed.content}),
            json!({"role":"user","content":results}),
        ];
        let request = body(
            "test-local",
            &session.messages,
            &session.tools_json,
            false,
            4096,
            false,
        );
        let msg = request["messages"].as_array().unwrap();
        assert_eq!(msg[0]["content"], prompt::SYSTEM_PROMPT);
        assert_eq!(msg[3]["tool_call_id"], "manual");
        assert!(
            msg[3]["content"]
                .as_str()
                .unwrap()
                .contains("Ferrite AI operator guide")
        );
        assert_eq!(msg[4]["tool_call_id"], "edit");
        assert!(
            msg[4]["content"]
                .as_str()
                .unwrap()
                .contains("Keep my project")
        );
        assert!(!dir.join("proposal.asm").exists());
        assert!(
            request["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["function"]["name"] == "run_build"
                    && t["function"]["parameters"].is_object())
        );
        session.save();
        let mut resumed = DesignerSession::new(config.clone(), ws.clone()).unwrap();
        assert_eq!(resumed.messages(), session.messages());
        let other = DesignerSession::new(
            DesignerConfig {
                base_url: "http://127.0.0.1:1234/v1".into(),
                chat: Some(ChatProtocol::Compatible),
                ..config
            },
            ws.clone(),
        )
        .unwrap();
        assert!(other.messages().is_empty());
        let legacy = DesignerSession::new(DesignerConfig::default(), ws).unwrap();
        assert!(legacy.messages().is_empty());
        resumed.reset().unwrap();
        assert_ne!(resumed.history_file(), legacy.history_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn truncated_invalid_and_duplicate_tool_calls() {
        let bad = call("bad", "write_file", "{");
        let partial = response(&completion(json!([bad]), "length")).unwrap();
        assert!(partial.tool_inputs.is_empty());
        let invalid = response(&completion(json!([bad]), "tool_calls")).unwrap();
        assert!(matches!(
            &invalid.tool_inputs[0],
            Some(ToolInput::Invalid(_))
        ));
        assert!(response(&completion(json!([bad, bad]), "tool_calls")).is_err());
    }

    #[test]
    fn images_are_opt_in_and_follow_all_parallel_tool_results() {
        let picture = json!({"type":"image","source":{"type":"base64","data":"AA==","media_type":"image/png"}});
        let history = vec![
            json!({"role":"assistant","content":[{"type":"tool_use","id":"a","name":"screenshot","input":{}},{"type":"tool_use","id":"b","name":"screen_text","input":{}}]}),
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":[picture]}, {"type":"tool_result","tool_use_id":"b","content":[{"type":"text","text":"READY"}]}]}),
        ];
        let text = messages(&history, false);
        assert_eq!(text.len(), 4);
        assert!(!serde_json::to_string(&text).unwrap().contains("AA=="));
        let vision = messages(&history, true);
        assert_eq!(vision[3]["role"], "tool");
        assert_eq!(
            vision[4]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AA=="
        );
    }

    #[test]
    fn ollama_requires_an_installed_model_and_advertised_capabilities() {
        let info =
            json!({"model_info":{"architecture":"qwen"},"capabilities":["completion","tools"]});
        assert!(check_ollama("local", &info, false).is_ok());
        assert!(check_ollama("local", &info, true).is_err());
        assert!(check_ollama("model:cloud", &info, false).is_err());
        let mut remote = info.clone();
        remote["remote_host"] = json!("cloud.example");
        assert!(check_ollama("alias", &remote, false).is_err());
        assert!(check_ollama("unknown", &json!({}), false).is_err());
        assert!(
            check_ollama(
                "base",
                &json!({"model_info":{"architecture":"qwen"},"capabilities":["completion"]}),
                false
            )
            .is_err()
        );
    }
}
