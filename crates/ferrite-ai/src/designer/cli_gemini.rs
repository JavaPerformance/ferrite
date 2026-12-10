//! Google's headless CLI uses its own Google login and stream-json protocol.
use super::{CliConfig, DesignerEvent, Parsed, StopKind, TOKEN_ENV, Usage, random_u64};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn check_cli(program: &Path) -> Result<(), String> {
    let help = super::run_short(program, &["--help"], std::time::Duration::from_secs(15))?;
    if [
        "--skip-trust",
        "--policy",
        "--allowed-mcp-server-names",
        "--output-format",
        "--extensions",
    ]
    .iter()
    .all(|flag| help.contains(flag))
    {
        Ok(())
    } else {
        Err("This Gemini CLI lacks the headless tool controls Ferrite needs. Update @google/gemini-cli and re-check.".into())
    }
}

pub(super) fn workspace(project: &Path) -> io::Result<PathBuf> {
    let data = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    }
    .ok_or_else(|| io::Error::other("Cannot locate the user's Ferrite data directory"))?;
    let id = super::super::fnv(project.canonicalize()?.as_os_str().as_encoded_bytes());
    Ok(data.join("ferrite/gemini-cli").join(id))
}

// Atomic replacement keeps concurrent runs on the same project from reading a partial config.
// All files are generated in Ferrite's own directory; the URL and token exist only in the child environment.
fn install(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|stored| stored == bytes) {
        return Ok(());
    }
    let tmp = path.with_extension(format!("{:016x}.tmp", random_u64()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let result = file.write_all(bytes).and_then(|()| {
        drop(file);
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(super) fn configure(
    cmd: &mut Command,
    cfg: &CliConfig,
    dir: &Path,
    mcp: Option<(&str, &str)>,
    resume: Option<&str>,
    instructions: &str,
) -> io::Result<()> {
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    let files = dir.join(".gemini");
    dirs.create(&files)?;
    let mut settings = json!({
        "security":{"auth":{"selectedType":"oauth-personal"}},
        "mcp":{"serverCommand":""},
        "hooksConfig":{"enabled":false}, "skills":{"enabled":false},
        "experimental":{"enableAgents":false},
        "tools":{"core":[],"allowed":[],"discoveryCommand":"","callCommand":""},
        "context":{"fileName":"FERRITE-CLI-CONTEXT.md","includeDirectories":[]},
        "telemetry":{"enabled":false},"privacy":{"usageStatisticsEnabled":false},
        "general":{"enableAutoUpdate":false,"enableAutoUpdateNotification":false}
    });
    let mut policy =
        String::from("[[rule]]\ntoolName = \"*\"\ndecision = \"deny\"\npriority = 950\n");
    let unused_server = format!("ferrite-none-{:016x}", random_u64());
    let server = if let Some((url, token)) = mcp {
        settings["mcpServers"] = json!({"ferrite":{"httpUrl":"${FERRITE_GEMINI_MCP_URL}","headers":{"Authorization":"Bearer ${FERRITE_MCP_TOKEN}"}}});
        policy
            .push_str("\n[[rule]]\ntoolName = \"*\"\nmcpName = \"ferrite\"\ndecision = \"allow\"\npriority = 960\n");
        cmd.env("FERRITE_GEMINI_MCP_URL", url).env(TOKEN_ENV, token);
        "ferrite"
    } else {
        // No provider-selected or user-configured MCP server for a music brief.
        settings["admin"] = json!({"mcp":{"enabled":false}});
        cmd.env_remove(TOKEN_ENV)
            .env_remove("FERRITE_GEMINI_MCP_URL");
        unused_server.as_str()
    };
    let policy_file = files.join("ferrite-policy.toml");
    let instruction_file = files.join("ferrite-instructions.md");
    install(
        &files.join("settings.json"),
        &serde_json::to_vec(&settings)?,
    )?;
    install(&policy_file, policy.as_bytes())?;
    install(&instruction_file, instructions.as_bytes())?;
    cmd.current_dir(dir)
        // Gemini reads this during early MCP discovery, before it processes --skip-trust.
        .env("GEMINI_CLI_TRUST_WORKSPACE", "true")
        .env("GEMINI_SYSTEM_MD", instruction_file)
        .env("GOOGLE_GENAI_USE_GCA", "true")
        .args([
            "--skip-trust",
            "--extensions",
            "none",
            "--allowed-mcp-server-names",
            server,
            "--policy",
        ])
        .arg(policy_file)
        .args([
            "--output-format",
            "stream-json",
            "--prompt",
            "Process the Ferrite request supplied on stdin.",
        ]);
    for key in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GEMINI_BASE_URL",
        "GOOGLE_VERTEX_BASE_URL",
        "GEMINI_CLI_AUTH_OVERRIDE",
    ] {
        cmd.env_remove(key);
    }
    if let Some(model) = &cfg.model {
        cmd.arg("--model").arg(model);
    }
    if let Some(id) = resume {
        if !session_id(id) {
            return Err(io::Error::other(
                "Invalid saved Gemini session ID. Choose New chat.",
            ));
        }
        cmd.arg("--resume").arg(id);
    }
    Ok(())
}

// Headless Gemini parses @paths and leading slash commands before sending the prompt.
// Pass the exact request as a JSON string, escaping @ so references remain literal.
pub(super) fn input(prompt: &str) -> String {
    format!(
        "Ferrite request (JSON string):\n{}",
        json!(prompt).to_string().replace('@', "\\u0040")
    )
}

fn session_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

#[derive(Default)]
pub(super) struct Stream {
    pub(super) text: String,
    pub(super) error: Option<String>,
}

impl Stream {
    pub(super) fn line(&mut self, line: &str) -> Vec<Parsed> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![];
        };
        let mut events = Vec::new();
        match v["type"].as_str() {
            Some("init") => {
                if let Some(id) = v["session_id"].as_str().filter(|id| session_id(id)) {
                    events.push(Parsed::Session(id.into()));
                }
                if let Some(model) = v["model"].as_str() {
                    events.push(Parsed::Model(model.into()));
                }
                events.push(Parsed::Event(DesignerEvent::RequestStart { request: 1 }));
            }
            Some("message") if v["role"] == "assistant" => {
                if let Some(text) = v["content"].as_str() {
                    self.text.push_str(text);
                    events.push(Parsed::Event(DesignerEvent::TextDelta(text.into())));
                }
            }
            Some("error") if v["severity"] != "warning" => {
                self.error = v["message"].as_str().map(str::to_owned);
            }
            Some("result") => {
                if let Some(stats) = v["stats"].as_object() {
                    let get = |k: &str| stats.get(k).and_then(Value::as_u64).unwrap_or(0);
                    events.push(Parsed::Usage(Usage {
                        input_tokens: get("input_tokens").saturating_sub(get("cached")),
                        output_tokens: get("output_tokens"),
                        cache_read_input_tokens: get("cached"),
                        ..Usage::default()
                    }));
                }
                let error = if v["status"] == "success" {
                    None
                } else {
                    Some(
                        v["error"]["message"]
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| self.error.clone())
                            .unwrap_or_else(|| "Gemini CLI reported an unsuccessful turn.".into()),
                    )
                };
                events.push(Parsed::Finished {
                    stop: if error.is_some() {
                        StopKind::Error
                    } else {
                        StopKind::EndTurn
                    },
                    text: self.text.clone(),
                    error,
                });
            }
            _ => {}
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_stream_keeps_reply_usage_and_error() {
        let mut stream = Stream::default();
        let uuid = "1fb7e7e8-956e-4de9-91c6-b87d040a3972";
        let first = stream
            .line(&json!({"type":"init","session_id":uuid,"model":"gemini-test"}).to_string());
        assert!(first.contains(&Parsed::Session(uuid.into())));
        assert!(
            stream
                .line(r#"{"type":"message","role":"user","content":"brief"}"#)
                .is_empty()
        );
        stream.line(r#"{"type":"message","role":"assistant","content":"one "}"#);
        stream.line(r#"{"type":"message","role":"assistant","content":"two","delta":true}"#);
        let end=stream.line(r#"{"type":"result","status":"success","stats":{"input_tokens":27,"cached":5,"output_tokens":3}}"#);
        assert!(end.contains(&Parsed::Finished {
            stop: StopKind::EndTurn,
            text: "one two".into(),
            error: None
        }));
        assert!(end.contains(&Parsed::Usage(Usage {
            input_tokens: 22,
            output_tokens: 3,
            cache_read_input_tokens: 5,
            ..Usage::default()
        })));
        stream.line(r#"{"type":"error","severity":"error","message":"login required"}"#);
        assert!(
            matches!(&stream.line(r#"{"type":"result","status":"error"}"#)[0],Parsed::Finished{stop:StopKind::Error,error:Some(e),..} if e=="login required")
        );
    }

    #[test]
    fn confines_tools_and_treats_prompt_references_as_text() {
        let dir = super::super::studio::PrivateDir::new().unwrap();
        let mut cmd = Command::new("gemini");
        let cfg = CliConfig::new(super::super::CliKind::Gemini);
        configure(
            &mut cmd,
            &cfg,
            &dir.0,
            Some(("http://127.0.0.1:12345/mcp", "TEST-FIXTURE-TOKEN")),
            None,
            "Ferrite fixture",
        )
        .unwrap();
        let settings = fs::read_to_string(dir.0.join(".gemini/settings.json")).unwrap();
        let value: Value = serde_json::from_str(&settings).unwrap();
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "GEMINI_CLI_TRUST_WORKSPACE"
                    && v == Some(std::ffi::OsStr::new("true")))
        );
        assert!(value["tools"]["core"].as_array().unwrap().is_empty());
        assert_eq!(
            value["mcpServers"]["ferrite"]["httpUrl"],
            "${FERRITE_GEMINI_MCP_URL}"
        );
        assert!(!settings.contains("TEST-FIXTURE-TOKEN"));
        assert_eq!(value["hooksConfig"]["enabled"], false);
        let prompt = input("/quit\ninspect @file and name@example.test");
        assert!(!prompt.contains('@'));
        assert_eq!(
            serde_json::from_str::<String>(prompt.split_once('\n').unwrap().1).unwrap(),
            "/quit\ninspect @file and name@example.test"
        );
        assert!(!session_id("latest"));
    }
}
