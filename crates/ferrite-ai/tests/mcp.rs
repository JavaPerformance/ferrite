//! MCP round trips with rmcp's own client: the `ferrite-mcp` binary over
//! stdio, and the in-process streamable HTTP server.

use std::path::PathBuf;

use base64::Engine as _;
use ferrite_ai::Workspace;
use ferrite_ai::mcp::{FerriteMcp, McpHttpServer};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock};
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use serde_json::{Map, Value, json};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-mcp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn text_of(r: &CallToolResult) -> String {
    r.content.iter().filter_map(|c| c.as_text().map(|t| t.text.clone())).collect::<Vec<_>>().join("\n")
}

fn png_of(r: &CallToolResult) -> Vec<u8> {
    let img = r.content.iter().find_map(ContentBlock::as_image).expect("an image");
    assert_eq!(img.mime_type, "image/png");
    base64::engine::general_purpose::STANDARD.decode(&img.data).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_round_trip() {
    let dir = tmp("stdio");
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_ferrite-mcp"));
    cmd.arg("--project").arg(&dir);
    let client = ().serve(TokioChildProcess::new(cmd).unwrap()).await.expect("connect");
    let info = client.peer_info().expect("server info");
    assert_eq!(info.server_info.as_ref().map(|s| s.name.as_str()), Some("ferrite"));
    let instructions = info.instructions.as_deref().unwrap_or("");
    assert!(instructions.contains("run_build") && instructions.contains(r#"read_manual({"topic":"studio"})"#));
    let guide = client
        .call_tool(CallToolRequestParams::new("read_manual").with_arguments(args(json!({"topic":"studio","line_count":80}))))
        .await
        .unwrap();
    assert!(text_of(&guide).contains("Learning loop for a game project"));

    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    for n in ["run_frames", "screenshot", "type_text", "assemble", "build", "run_build", "new_project", "make_graphics", "music", "sound_effect"] {
        assert!(names.contains(&n), "missing {n}: {names:?}");
    }
    let shot = tools.iter().find(|t| t.name == "screenshot").unwrap();
    assert_eq!(shot.input_schema.get("additionalProperties"), Some(&json!(false)));
    assert_eq!(shot.annotations.as_ref().and_then(|a| a.read_only_hint), Some(true));

    // Type into BASIC, then read the screen as text and as an image.
    let r = client
        .call_tool(CallToolRequestParams::new("type_text").with_arguments(args(json!({"text": "PRINT 2+2"}))))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true));
    assert!(text_of(&r).contains(" 0|4"), "{}", text_of(&r));
    let r = client
        .call_tool(CallToolRequestParams::new("screenshot").with_arguments(args(json!({"scale": 1}))))
        .await
        .unwrap();
    let png = png_of(&r);
    assert_eq!(&png[1..4], b"PNG");
    let img = zx_gfx::Image::decode_png(&png).unwrap();
    assert_eq!((img.width, img.height), (352, 296));

    // Errors come back as error results, not protocol errors.
    let r = client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(args(json!({"path": "../../etc/passwd"}))))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    let r = client.call_tool(CallToolRequestParams::new("run_frames").with_arguments(args(json!({"frames": -1})))).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text_of(&r).contains("minimum"), "{}", text_of(&r));

    // A whole game through MCP.
    let r = client
        .call_tool(CallToolRequestParams::new("new_project").with_arguments(args(json!({"name": "mcpgame", "title": "MCP Game", "template": "minimal"}))))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text_of(&r));
    let r = client
        .call_tool(CallToolRequestParams::new("run_build").with_arguments(args(json!({"screenshot": true}))))
        .await
        .unwrap();
    assert_ne!(r.is_error, Some(true), "{}", text_of(&r));
    assert!(text_of(&r).contains("MCP GAME"), "{}", text_of(&r));
    png_of(&r);
    assert!(dir.join("build/mcpgame.tap").is_file());
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_round_trip() {
    let dir = tmp("http");
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let server = McpHttpServer::start(FerriteMcp::new(ws.clone()), 0).unwrap();
    assert!(server.addr().ip().is_loopback());
    // Without the bearer token nothing is served.
    let resp = reqwest::Client::new()
        .post(server.url())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"x","version":"1"}}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let transport = StreamableHttpClientTransport::from_config(
        rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(server.url()).auth_header(server.token()),
    );
    let client = ().serve(transport).await.expect("connect over HTTP");
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.len() >= 25);
    let r = client
        .call_tool(CallToolRequestParams::new("run_frames").with_arguments(args(json!({"frames": 120, "screenshot": true, "scale": 1}))))
        .await
        .unwrap();
    assert!(text_of(&r).contains("ran 120 of 120 frames"), "{}", text_of(&r));
    let png = png_of(&r);
    assert!(png.len() > 100);
    // The app's workspace is the one the client drives.
    assert!(ws.lock().unwrap().machine.frame_count() >= 120);
    client.cancel().await.unwrap();

    // A request with a browser Origin is refused (no cross-site use).
    let resp = reqwest::Client::new()
        .post(server.url())
        .header("origin", "https://evil.example")
        .bearer_auth(server.token())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"x","version":"1"}}}"#)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error(), "{}", resp.status());
    server.stop();
}

/// The app's server: the approval hook (the same classifier as the API
/// loop) refuses a write, the activity sink sees every call, and a
/// cancelled session refuses further calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_approval_and_activity() {
    use ferrite_ai::designer::Approval;
    use ferrite_ai::mcp::ToolActivity;
    use ferrite_ai::tools::ApprovalRequest;
    use std::sync::{Arc, Mutex};

    let dir = tmp("approval");
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let asked: Arc<Mutex<Vec<ApprovalRequest>>> = Arc::default();
    let seen: Arc<Mutex<Vec<ToolActivity>>> = Arc::default();
    let (a, s) = (asked.clone(), seen.clone());
    let stop = tokio_util::sync::CancellationToken::new();
    let server = FerriteMcp::new(ws)
        .with_approval(Arc::new(move |r: &ApprovalRequest| {
            a.lock().unwrap().push(r.clone());
            Approval::Deny("not now".into())
        }))
        .with_activity(Arc::new(move |e| s.lock().unwrap().push(e)))
        .with_cancel(stop.clone());
    let server = McpHttpServer::start(server, 0).unwrap();
    let transport = StreamableHttpClientTransport::from_config(
        rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(server.url()).auth_header(server.token()),
    );
    let client = ().serve(transport).await.expect("connect");
    let r = client
        .call_tool(CallToolRequestParams::new("write_file").with_arguments(args(json!({"path": "a.txt", "content": "x"}))))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text_of(&r).contains("did not allow") && text_of(&r).contains("not now"), "{}", text_of(&r));
    assert!(!dir.join("a.txt").exists());
    assert_eq!(asked.lock().unwrap().len(), 1);
    let r = client.call_tool(CallToolRequestParams::new("screenshot").with_arguments(args(json!({"scale": 1})))).await.unwrap();
    png_of(&r);
    {
        let seen = seen.lock().unwrap();
        let kinds: Vec<&str> = seen
            .iter()
            .map(|e| match e {
                ToolActivity::Started { .. } => "start",
                ToolActivity::Denied { .. } => "denied",
                ToolActivity::Finished { .. } => "finished",
            })
            .collect();
        assert_eq!(kinds, ["start", "denied", "finished", "start", "finished"]);
        assert!(matches!(&seen[3], ToolActivity::Started { name, input, .. } if name == "screenshot" && input["scale"] == 1));
        assert!(matches!(&seen[4], ToolActivity::Finished { output, .. } if output.images().count() == 1));
    }
    // Stopped: nothing runs any more.
    stop.cancel();
    let r = client.call_tool(CallToolRequestParams::new("registers").with_arguments(args(json!({})))).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(text_of(&r).contains("cancelled"), "{}", text_of(&r));
    client.cancel().await.unwrap();
    server.stop();
}

#[tokio::test]
async fn compact_mcp_checks_specialist_writes_before_execution() {
    use ferrite_ai::designer::Approval;
    use ferrite_ai::tools::ApprovalRequest;
    use std::sync::Arc;
    let dir = tmp("compact-denial");
    let ws = Workspace::new(&dir).unwrap().into_shared();
    let server = FerriteMcp::designer(ws).with_approval(Arc::new(|req: &ApprovalRequest| {
        assert_eq!(req.tool, "write_file");
        Approval::Deny("test refusal".into())
    }));
    let stop = tokio_util::sync::CancellationToken::new();
    let defs = server.mcp_tools();
    assert!(defs.len() <= 12 && defs.iter().any(|t| t.name == "find_tools"));
    let args = json!({"name":"write_file","arguments":{"path":"test.c","content":"test"}});
    let result = server.call("use_tool".into(), args, stop.clone()).await;
    assert!(result.is_error && result.text_content().contains("test refusal"));
    assert!(!dir.join("test.c").exists());
    let bad = json!({"name":"write_file","arguments":{"bogus":42}});
    assert!(server.call("use_tool".into(), bad, stop).await.text_content().contains("invalid input"));
}
