//! `ferrite-mcp`: Ferrite's emulator and game-development tools as an MCP
//! server.
//!
//! ```text
//! ferrite-mcp --project DIR [--model 48k|128k|...] [--kit DIR] [--http PORT]
//! ```
//!
//! Without `--http` it speaks MCP on stdin/stdout (Claude Code:
//! `claude mcp add ferrite -- /path/to/ferrite-mcp --project DIR`). With
//! `--http PORT` it serves streamable HTTP at http://127.0.0.1:PORT/mcp
//! (loopback only).

use std::path::PathBuf;
use std::process::ExitCode;

use ferrite_ai::Workspace;
use ferrite_ai::mcp::{self, FerriteMcp};

const USAGE: &str = "usage: ferrite-mcp --project DIR [--model ID] [--kit DIR] [--http PORT]

  -p, --project DIR
                  the game project directory (created if missing); every file
                  tool is confined to it. Default: the current directory.
  --model ID      machine model: 16k 48k 128k plus2 plus2a plus3 pentagon tc2048
                  (default 48k)
  --kit DIR       the Ferrite Game Kit sources (default: $FERRITE_KIT_DIR, or
                  games/kit of the source tree this was built from)
  --http PORT     serve streamable HTTP on http://127.0.0.1:PORT/mcp (bearer token
                  printed at start, or FERRITE_MCP_TOKEN) instead of
                  stdio (loopback only; PORT 0 picks a free port)
  -h, --help      this help
  -V, --version   the version";

fn main() -> ExitCode {
    let mut project: Option<PathBuf> = None;
    let mut model = zx::Model::Spectrum48k;
    let mut kit: Option<PathBuf> = None;
    let mut http: Option<u16> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| match args.next() {
            Some(v) => Ok(v),
            None => Err(format!("{name} needs a value")),
        };
        let r: Result<(), String> = (|| {
            match a.as_str() {
                "--project" | "-p" => project = Some(PathBuf::from(value("--project")?)),
                "--model" => {
                    let id = value("--model")?;
                    model = zx::Model::from_id(&id).ok_or(format!("unknown model '{id}'"))?;
                }
                "--kit" => kit = Some(PathBuf::from(value("--kit")?)),
                "--http" => http = Some(value("--http")?.parse().map_err(|_| "--http needs a port number".to_string())?),
                "--help" | "-h" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                "--version" | "-V" => {
                    println!("ferrite-mcp {}", env!("CARGO_PKG_VERSION"));
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument '{other}'\n\n{USAGE}")),
            }
            Ok(())
        })();
        if let Err(e) = r {
            eprintln!("ferrite-mcp: {e}");
            return ExitCode::from(2);
        }
    }
    let dir = project.unwrap_or_else(|| PathBuf::from("."));
    let mut ws = match Workspace::with_model(&dir, model) {
        Ok(ws) => ws,
        Err(e) => {
            eprintln!("ferrite-mcp: project directory {}: {e}", dir.display());
            return ExitCode::from(1);
        }
    };
    if let Some(k) = kit {
        if !k.is_dir() {
            eprintln!("ferrite-mcp: --kit {} is not a directory", k.display());
            return ExitCode::from(2);
        }
        ws.kit_dir = Some(k);
    }
    let root = ws.root().to_path_buf();
    let server = FerriteMcp::new(ws.into_shared());
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("ferrite-mcp: {e}");
            return ExitCode::from(1);
        }
    };
    let result = rt.block_on(async move {
        match http {
            None => {
                eprintln!("ferrite-mcp: project {} ({}), MCP on stdio", root.display(), model.name());
                mcp::serve_stdio(server).await
            }
            Some(port) => {
                let listener = mcp::bind_local(port).await?;
                let token = std::env::var("FERRITE_MCP_TOKEN").ok().filter(|t| t.len() >= 16).unwrap_or_else(mcp::new_token);
                let url = format!("http://{}/mcp", listener.local_addr()?);
                eprintln!("ferrite-mcp: project {} ({}), MCP at {url}", root.display(), model.name());
                eprintln!("ferrite-mcp: clients must send the header: Authorization: Bearer {token}");
                eprintln!("ferrite-mcp: e.g. claude mcp add --transport http ferrite {url} --header \"Authorization: Bearer {token}\"");
                eprintln!("ferrite-mcp: (set FERRITE_MCP_TOKEN to keep the same token across launches)");
                let ct = tokio_util::sync::CancellationToken::new();
                let stop = ct.clone();
                tokio::spawn(async move {
                    let _ = tokio::signal::ctrl_c().await;
                    stop.cancel();
                });
                mcp::serve_http(server, listener, ct, token).await
            }
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ferrite-mcp: {e}");
            ExitCode::from(1)
        }
    }
}
