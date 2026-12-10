# ferrite-ai

The embedded Designer advertises starter tools and discovers specialist schemas through `find_tools`. Calls through `use_tool` use the underlying tool’s validation, approvals and activity reporting. Standalone MCP advertises every tool directly.

Ferrite's AI game designer backend:

* **One tool registry** (`tools`): tools that drive one emulated
  Spectrum (`zx::Machine`) and one project directory (a `Workspace`).
* **An MCP server** (`mcp`, binary `ferrite-mcp`) that exposes the
  registry to any MCP client (Claude Code, Claude Desktop) over stdio or
  streamable HTTP on 127.0.0.1, using the official Rust SDK (`rmcp` 3.8).
* **The Designer loop** (`designer`) connects the desktop chat to Claude Messages
  or a Chat Completions model with function calling. Ollama, LM Studio and llama.cpp
  use a local server. OpenAI, Mistral, Groq and xAI use their own HTTPS endpoints.
  Each route uses the same tool registry, project context and approval controls.
  [Choose a provider in Studio](../../docs/studio/AI-REFERENCE.md#choose-a-designer-model)
* **The CLI backends** (`designer::cli`): the same panel driven by the
  user's logged-in Claude Code, Codex or Gemini CLI (their subscription, no API
  key): the CLI gets the tools from a per-message MCP server with the same
  approvals, and its JSONL stream becomes the same events.

Not a default workspace member: `cargo build -p ferrite-ai`.

## Tools

Every tool has a description written for a model and a JSON schema with
`additionalProperties: false`; every input is validated against it before
the tool runs (invalid input is an error result the model can correct).
Outputs are compact text (cut at 16 000 characters with a note); images
are returned only by `screenshot`, or when a tool is asked for one
(`screenshot: true`, `preview: true`). Screenshots are 1x (352x296, every
Spectrum pixel visible, about 140 image tokens) unless `scale` 2 or 3 is
asked for: they stay in the conversation, so every later request pays for
them again. Addresses may be numbers (`32768`,
`$8000`, `0x8000`, `8000h`) or labels of the last assemble/build
(`player_x`, `main.loop`, `table+4`).

| Tool | What it does |
|---|---|
| `read_manual` | Search the bundled C, BASIC, Kit and Studio guides. Each match gives a topic and line number. |
| `project_info` | Project directory, manifest, sources, last build, machine, kit/music availability |
| `new_project` | Creates and build-checks an assembly, C or BASIC project with a minimal or Kit template. Compiled Kit games share the Studio’s editable ship starter. |
| `assemble` | The project's main source (the default): the project built as `build` builds it, C sources too, nothing written; another file: z80-asm with `include "file"` expansion and INCBIN from the project. Errors as `file:line:col` + the source line; address ranges, entry, symbols (filterable), a listing for a line range (C lines too); `load`/`run` to poke the code into memory and jump to it |
| `build` | The project build (`zxc::project`, as the studio builds: asm with `include` expanded, C compiled, the Game Kit's modules and bindings, zx-pack): `build/<name>.tap` / `.tzx` (BASIC loader, ZX0 blocks, turbo), the generated `build/include/kit.h`/`kit.bas` (and `asm.h`) for reading, the build report |
| `run_build` | Build, reset a machine of the manifest's model, load the tape (LOAD "" typed), run to the entry point (breakpoint), run N more frames with an optional input script; load time, status, screen text, optional screenshot (`scale` 1-3, default 1) |
| `machine_reset`, `set_speed`, `load_file` | Reset / switch model (16k 48k 128k plus2 plus2a plus3 pentagon tc2048), CPU multiplier, load any project file the emulator reads (tapes, snapshots, .scr, .dsk, ROMs) |
| `run_frames` | Run N frames (max 30 000) with a timed key/joystick script (`[{"at":0,"frames":10,"keys":["P"]}]`), stop at breakpoints or when `until_text` appears; optional screenshot (`scale` 1-3, default 1) |
| `type_text` | Type into BASIC like a person: 48K keywords entered with their keys (`PRINT`, `GO TO`, `RANDOMIZE USR`, `LOAD "" CODE`, functions in E mode), strings literal; 128 BASIC letter by letter (the 128K menu is handled); returns the screen text |
| `screenshot` | PNG of the last frame, 1x (default) to 3x, full (352x296) or paper (256x192); the Timex's 704-wide frame is sampled to the same aspect |
| `screen_text` | OCR of the 32x24 text screen against the ROM font, the CHARS font, or a font at an address; optional attributes |
| `read_memory`, `write_memory` | Hex dump with labels (current map or a 128K bank), POKE |
| `registers`, `disassemble` | Registers/flags/IM/IFF/T-state/paging/next instruction; disassembly with bytes and labels |
| `debug_run` | Breakpoints (with conditions such as `A == 0 && (HL) > $80`) and memory/port watchpoints, run until one triggers; stop reason, registers, code at PC |
| `step` | Single-step or step over N instructions, listing what ran |
| `call_routine` | Test one routine in one call: optional `registers` (A F B C D E H L, AF BC DE HL IX IY as numbers or labels, `alt` {AF BC DE HL}), `memory` pokes (`[{address, bytes\|hex\|value, size}]`), `sp`, `interrupts` (default off: DI during the call), `max_tstates` (default 2 frames, at most 100), `breakpoints`, `watch` (labels: up to the next label, max 16 bytes; addresses: 1 byte; or `{address, length}`), `screen_region` (x/y/w/h in cells or pixels, PNG crop at 1x/2x), `screen_text`, `assemble` (load the project's code first), `restore` (default true), `args` (in order or `{name, value}`: placed per the routine's `;@` contract, or a compiled C function's or BASIC SUB/FUNCTION's calling convention (STDCALL/FASTCALL too), stack arguments included; the report adds the contract, the arguments with their registers, and the outputs by name and type: `outputs: even = true (Z)`). Snapshots the machine, pushes the current PC as a return address, runs until that RET (SP back), the T-state limit, HALT with interrupts off, a jump to 0000 or into screen memory, a breakpoint or Stop. Reports how it ended, exact T-states, registers and flags before/after (changed marked), stack depth, memory changes outside the stack (screen as pixel rows / cells, other ranges merged with labels, old -> new, 12 ranges x 16 bytes), watches, the crop/text. `restore: true` puts the machine back exactly (memory, registers, T-state, frame); `restore: false` keeps the effects and saves the state before as `before_call`. Approval like other long runs (more than 3000 frames: never, at the cap of 100) |
| `routines` | The project's routines (read-only): global code labels (data labels and EQU constants left out) in the project's `.asm`/`.inc`/`.z80`/`.s`/`.a80` files, not `kit/` unless `kit: true`, with `file:line-end`, the address after an assemble/build and the comment block above, on and right below the label (its contract), name prefixes and rule lines stripped; `filter` (name substring), `file`; at most 150 entries / 6 comment lines each, and how many lack a header comment. In a C project each contract also shows its `kit.h`/`asm.h` prototype (`C (kit.h): uint8_t kit_rand(uint16_t *seed);`), in a BASIC project its `kit.bas`/`asm.bas` DECLARE, and the compiled C functions and BASIC SUBs/FUNCTIONs are listed with their contracts |
| `compile` | Read-only: compile the project's C and BASIC; warnings (and the features the zxbc fallback built, as gaps), code and zeroed-data sizes, the functions (file:line, bytes); with `function` (or `file` + `from_line`/`to_line`) the generated code with its source lines, addresses, T-states per instruction (taken/not taken) and the total, and the function's contract (registers in and out) |
| `run_tests` | The project's Z80 unit tests (`tests/*.toml`, run by the zx-unit crate: format in [crates/zx-unit/README.md](../zx-unit/README.md)): builds the current sources, loads them into a fresh machine of the project's model (the shared machine is not touched) and runs each test from the same clean state; `filter` (name or routine substring), `file`, `update_snapshots` (write missing or differing PNG snapshots). Returns a summary line, `ok`/`FAIL` per test with T-states (and `max_cost`), and expected vs actual for each failure (labels shown); passing tests are listed up to 40. Approval: none, except writing snapshots (create/overwrite file) and runs past 3000 frames (long run) |
| `frame_budget` | Over N frames (with an input script): busy / halted / contention per frame (avg, min, max), frames with no HALT, busiest scanline bands |
| `save_state`, `restore_state` | Named in-memory states; optionally a .szx/.z80/.sna snapshot file |
| `convert_image` | PNG -> .scr (zx-gfx: fit, dither, bright, forced ink/paper, monochrome), optional DB source and preview |
| `make_graphics` | ASCII art -> assembler data: sprites (masked from transparent spaces or generated, pre-shifted copies with a DW table = the kit's sprite format), tiles/UDGs, a font overriding the ROM font, the kit's glyph planes; preview sheet |
| `music` | zx-music AY songs (Pro Tracker 3 compatible text format; AY = 128K or an AY interface): `example`, `check`, `preview` (reference player: notes/volumes per channel over time), `export` (.pt3, DB data, the Z80 player source) |
| `sound_effect` | zx-music beeper effects for every model, kept in `sound/effects.json`: `list` (presets jump/coin/laser/explosion/hit/powerup/step and the project's, with duration, frames blocked, size), `set` (from segments `tone`/`sweep`/`noise`/`pause` in Hz and ms, exact `raw_*` engine segments, or `from_preset`), `remove`, `preview` (exact duration from zx-music's OUT-by-OUT model, pitch range; `wav: true` writes `.ferrite/sfx_<name>.wav`), `export` (engine + effects as `sound/beeper.asm`: `ld hl,sfx_NAME : call beep_play`). The engine blocks the game (interrupts off) for the effect's length, which the tool reports in frames |
| `list_files`, `read_file`, `write_file`, `patch_file` | Project files. `read_file`: a file up to 10 000 characters whole; a longer one read without a range gives its first 100 lines (at most 5 000 characters) and an outline (global labels, Markdown headings or TOML sections with line numbers); ranges (`start_line` with `max_lines` or `end_line`) stop at 12 000 characters on a whole line and say where to continue. `patch_file`: exact string replacement (`old`/`new`, unique unless `replace_all`), or several `edits: [{old, new, replace_all}]` applied in order, all or none, as one write with one approval |

**Confinement.** Every path is project-relative. `..`, absolute paths,
`~`, drive letters, backslashes and NUL are refused; no symbolic link is
followed (not even one pointing inside the project); writes go to a
temporary file renamed over the target; includes may not leave the
project. `.ferrite/` at the project root is reserved for the designer
(conversation, archives) and invisible to the tools.

**zx-music**: `music` uses its song model, text format, PT3 writer,
reference player and Z80 player; `sound_effect` uses its beeper effects
(`beeper::SoundEffect`, presets, `render_outs` / `render_audio`,
`export::beeper_asm`). The system prompt tells the model that AY music
needs the 128K and that beeper effects work everywhere but stop the game
while they play.

**Routine contracts**: the system prompt asks the model to keep a header
comment above every routine it writes or changes (what it does, inputs,
outputs, registers clobbered, rough cost in T-states), to read contracts
with `routines` before reading routine bodies, and to test a new or
changed routine with `call_routine` before running the whole game, then
to keep it tested: a `[[test]]` in `tests/<name>.toml` for each routine it
creates or fixes (especially maths, collision and screen addressing),
`max_cost` for routines in the frame loop, and `run_tests` after each
round of changes. New kit projects come with `tests/kit.toml` (the Kit's
own tests). `call_routine`'s machinery (`zx_unit::call`), the routine
parser behind `routines` and the screen OCR live in the zx-unit crate,
shared with the test runner, the app's Project tab and
`ferrite --test-project`. A
separate `routines` tool rather than more output from `assemble` or the
`read_file` outline: those carry no comments, and `assemble` can change
the machine (`load`/`run`), while `routines` is read-only and works before
the first assemble.

## MCP server

```sh
cargo build -p ferrite-ai --release --bin ferrite-mcp
# -> target/release/ferrite-mcp (or $CARGO_TARGET_DIR/release/ferrite-mcp)
ferrite-mcp --project DIR [--model 48k] [--kit DIR] [--http PORT]
```

The project directory is created if missing; every file tool is confined
to it. `--kit` defaults to `$FERRITE_KIT_DIR`, else `games/kit` of the
source tree the binary was built from. Logs go to stderr (stdout is the
MCP channel).

**Claude Code** (stdio):

```sh
claude mcp add ferrite -- /path/to/ferrite-mcp --project /path/to/my-game
claude mcp list            # check it connects; then e.g. "make a Snake game with the ferrite tools"
```

**Claude Desktop**: Settings > Developer > Edit Config
(`claude_desktop_config.json`), then restart the app:

```json
{
  "mcpServers": {
    "ferrite": {
      "command": "/path/to/ferrite-mcp",
      "args": ["--project", "/path/to/my-game"]
    }
  }
}
```

**HTTP** (e.g. a running app exposing its machine):
`ferrite-mcp --project DIR --http 7860` serves
`http://127.0.0.1:7860/mcp` (streamable HTTP). It binds the loopback
interface only, accepts only loopback `Host` headers (DNS rebinding),
refuses requests that carry a browser `Origin`, and requires a bearer token
on every request: other processes and users on the same machine can reach a
loopback port, so the token is what keeps them out. It is printed at start
(random per launch; set `FERRITE_MCP_TOKEN`, 16+ characters, to keep one).
Claude Code:
`claude mcp add --transport http ferrite http://127.0.0.1:7860/mcp --header "Authorization: Bearer TOKEN"`.
From Rust, `McpHttpServer::token()` gives the token.

From Rust (the desktop app):

```rust
let ws: ferrite_ai::SharedWorkspace = ferrite_ai::Workspace::new(dir)?.into_shared();
let server = ferrite_ai::mcp::McpHttpServer::start(ferrite_ai::mcp::FerriteMcp::new(ws.clone()), 0)?;
println!("{}", server.url());   // runs on its own thread and runtime; server.stop() / drop
```

Tool calls run one at a time on a blocking thread with the workspace
locked; a client's cancellation stops a long run at the next frame. A plain
server (the `ferrite-mcp` binary) runs every call: MCP clients ask the user
before tool calls themselves. The desktop app's server for the CLI
backends adds three hooks (all off by default):

```rust
use ferrite_ai::mcp::{FerriteMcp, ToolActivity};
let server = FerriteMcp::new(ws.clone())
    // The registry's approval classifier + the panel's policy, as in the API
    // loop: a refused call is not run; the client gets the same error result
    // ("Not run: the user did not allow this (...)").
    .with_approval(policy)
    // Started { id, name, input } / Denied { .. } / Finished { id, name, output }:
    // the panel's tool cards and thumbnails, whatever the client's stream format.
    .with_activity(std::sync::Arc::new(|a: ToolActivity| { /* ... */ }))
    // Cancelled: the running call stops at the next frame, later calls are refused.
    .with_cancel(stop_token);
```

## Designer API (for the desktop app)

```rust
use ferrite_ai::designer::*;

let ws = ferrite_ai::Workspace::new("my-game")?.into_shared();   // share with the UI
let mut session = DesignerSession::new(DesignerConfig::default(), ws.clone())?; // resumes .ferrite/conversation.json
session.set_approval_policy(std::sync::Arc::new(|r: &ferrite_ai::tools::ApprovalRequest| {
    // r.kind: CreateFile / OverwriteFile / BuildOutput / LongRun; r.summary for the dialog
    Approval::Allow
}));
let cancel: CancelHandle = session.cancel_handle();               // for the Stop button (any thread)

// On a worker thread (send blocks; use send_async inside a tokio runtime):
let outcome = session.send("Make a Snake game for the 48K", |event| tx.send(event).unwrap())?;
```

* `send` runs the loop: stream a response (SSE), execute its tool calls
  one by one (the machine is shared) and return all results of a turn in
  one user message, repeat until `end_turn`, the step limit
  (`max_requests_per_send`, 60: before the last request a system note
  asks the model to sum up, and tool calls it still makes are not run;
  `RequestBudget` with the notice "Step limit reached — type continue to
  go on"), the cost budget (`max_cost_per_send_usd`, $5; a system note at
  80 % asks the model to wrap up) or `cancel()`.
  `SendOutcome { stop, text, cost_usd, requests }`.
* Events (`DesignerEvent`): `RequestStart`, `TextDelta`, `ThinkingDelta`
  (summarised reasoning and progress notes), `ToolCallStart`,
  `ToolInputDelta` (eager input streaming), `ToolCallReady` (validated
  input), `ToolResult` (text + `Thumbnail`s of screenshots: small PNG and
  the full one), `ApprovalDenied`, `Usage` (this response and running
  totals, with cost; the context size is `request.prompt_tokens()`),
  `Steps { used, limit }` (after each `RequestStart`), `Retrying` (attempt, delay, reason;
  `discard_partial` voids text streamed since `RequestStart`), `Refusal`
  (category, explanation), `Fallback` (server-side model switch),
  `Compaction`, `Notice`, `Error`, `Done(StopKind)`.
* `messages()` is the conversation as sent (to render a resumed chat),
  `totals()` the usage/cost so far, `reset()` starts over (the old file is
  kept as `conversation-<n>.json`).
* Thread notes: tool runs hold the workspace lock (a long `run_frames` can
  take a second), so render with `try_lock`. The approval policy is called
  on a worker thread without the lock and may block on a dialog; answer
  `Deny` if the user cancels meanwhile. `DesignerSession` and its
  `send_async` future are `Send`.

What the loop does with the API:

* `POST {base_url}/v1/messages`, `anthropic-version: 2026-10-21`,
  `x-api-key` (or `Authorization: Bearer` + `anthropic-beta:
  oauth-2025-04-20`), `stream: true`, `max_tokens: 64000`,
  `thinking: {type: adaptive, display: summarized}`,
  `output_config: {effort: high}` (explicit; configurable), no sampling
  parameters, no forced `tool_choice`.
* Prompt caching: tools (fixed order) and the frozen system prompt first,
  `cache_control` on the system block plus top-level automatic caching for
  the conversation tail. A `Notice` reports a request after the first that
  read nothing from the cache.
* Server-side refusal fallbacks (`fallbacks: "default"`, beta
  `server-side-fallback-2026-07-01`) and server-side compaction
  (`context_management` `compact_20260112`, beta `compact-2026-01-12`), both
  on by default and configurable. Content before a mid-output `fallback`
  block is echoed back as text only, and its tool calls are not run;
  `usage.iterations` prices each attempt at its own model.
* `stop_reason` is checked before content: `refusal` (shown, tools never
  run; a declined first message is dropped so it can be rephrased),
  `max_tokens` (tool calls in a truncated turn are not run: each gets an
  error result asking to re-issue it smaller; plain text truncation ends
  the send), `pause_turn` (re-sent without a user message, merged into the
  same turn), `tool_use`, `end_turn`, `model_context_window_exceeded`.
* Every tool input streamed with `eager_input_streaming: true` is parsed
  strictly and validated against the schema; failures become `is_error`
  results (`{"INVALID_JSON": "..."}` or the schema error).
* The full assistant `content` (thinking blocks with signatures, tool_use,
  compaction blocks) is appended to the history unchanged; the history is
  append-only. Saved conversations remember a hash of the system prompt and
  tools; if a new version changed them, requests set
  `thinking.block_binding.prefix_mismatch_behavior: drop_block` (beta
  `thinking-binding-controls-2026-08-01`), as they do after a 400 about
  thinking signatures.
* Retries: 408/409/429/5xx/529, network errors and mid-stream `error`
  events, up to `max_retries` (6) with exponential backoff (1 s doubling,
  jitter, max 60 s) or the server's `retry-after` / `retry-after-ms`.
  Other 4xx are reported with a hint (key, model name, size).

### Configuration (`DesignerConfig`)

| Field | Default |
|---|---|
| `model` | `claude-opus-5-5` (`set_model_effort` changes it between sends) |
| `effort` | `high` (low, medium, high, xhigh, max; `set_model_effort` too) |
| `max_tokens` | 64000 |
| `thinking_display` | `summarized` |
| `base_url` | `https://api.anthropic.com` for Claude Messages. Chat Completions takes the base preceding `/chat/completions`. |
| `chat`, `model_images` | `None`, `false`. Select `ChatProtocol::Ollama` or `Local` for a loopback server, or `Compatible` for a hosted chat API. Image input is opt-in on these routes. |
| `credentials` | `Auto`: `ANTHROPIC_API_KEY`, else `ant auth print-credentials --access-token` (if the Anthropic CLI is installed and logged in; cached 4 min). Or `ApiKey(key)` from the app's settings, `OAuthToken(token)` |
| `fallbacks`, `compaction`, `eager_input_streaming` | true (turn the last off for proxies that reject the field) |
| `max_requests_per_send`, `max_cost_per_send_usd` | 60, Some(5.0) |
| `max_retries`, `retry_base_delay`, `max_retry_delay`, `read_timeout` | 6, 1 s, 60 s, 300 s |
| `price` | list prices per model (`designer::pricing`), override per MTok |
| `persist`, `resume` | true, true |
| `extra_betas`, `thumbnail_width` | none, 176 |

**Model and effort per message** (the app's speed modes):
`session.set_model_effort("claude-sonnet-5-5", "medium")` before a `send`
changes the model and effort of the following requests on the same
session and conversation (empty values keep the current ones). Thinking
blocks go back unchanged (the API drops what the new model can't read);
the first request after a switch reads no prompt cache (caches are per
model, and the effort is part of the cached prefix), and if that request
is large the loop says so once with a `Notice` ("... re-read the
conversation without the cache (once)"). `Usage.model` is the model that
answered.

`examples/designer_chat.rs` is a terminal host of the same API (it calls
the real API).

## CLI backends: Claude Code, Codex and Gemini CLI (`designer::cli`)

`CliSession` runs the user's signed-in `claude`, `codex` or `gemini`
executable. All three use Ferrite's tool cards, approvals, Stop button and
live Spectrum. For Gemini, run `gemini` once and choose **Login with Google**.
The Designer accepts optional model IDs and resumes each game's own Gemini session.

```rust
use ferrite_ai::designer::cli::*;
let mut cfg = CliConfig::new(CliKind::ClaudeCode);   // also Codex and Gemini
cfg.model = claude_code_model("sonnet");              // default Some("opus"); None: the CLI's own default
cfg.effort = Some("high".into());
cfg.max_steps = 60;                                   // tool calls per message (the default)
cfg.compact_at_tokens = 160_000;                      // summarise near this size (the default; 0: the CLI's)
let mut s = CliSession::new(cfg, ws.clone())?;        // continues .ferrite/claude-code-session.json
s.set_approval_policy(policy);                        // same trait as DesignerSession
let cancel = s.cancel_handle();                       // same CancelHandle type
let outcome = s.send("Make the bat faster", |event| tx.send(event).unwrap())?;
s.set_model_effort(Some("sonnet".into()), Some("medium".into())); // the next send (a resume) only
// detect(kind, None) -> CliInfo { path, version } (runs only `--version`)
```

`set_model_effort` changes the model and effort of the following sends
on the same CLI session (None or empty: the CLI's own default, no flag):
Claude Code gets `--model`/`--effort` on the `--resume` run, Codex `-m`
and `-c model_reasoning_effort="E"` on `exec resume`. The conversation
goes on; the first request after a model switch re-reads it without the
cache.

Each `send`:

1. starts an `McpHttpServer` on the session's workspace (127.0.0.1, random
   port, fresh bearer token) with `with_approval`, `with_activity`,
   `with_cancel` and `with_steps`, for this send only;
2. runs the CLI in a process group of its own
   (Linux: `PR_SET_PDEATHSIG`, so it dies with the app; `stop_all()` at app
   exit), with the user's message on stdin. Claude Code and Codex start in
   the project directory. Gemini starts in a Ferrite-owned directory specific
   to that project and accesses the project through Ferrite's tools;
3. reads its stdout as JSONL (partial lines buffered, unknown events and
   non-JSON lines ignored) into `DesignerEvent`s: text and reasoning as they
   stream, `SubscriptionUsage { total, turns, api_equivalent_usd, model,
   context_tokens }` after every model request (Claude Code: per
   `message_stop`, with the request's whole prompt as the context size and
   the model from `message_start`/`init`; Codex: per `turn.completed`, the
   only usage `exec --json` gives, so no context size), `Steps { used,
   limit }` on every tool call (no price), notices (rate-limit warnings,
   retries, compaction, refused tools), `Error` with the CLI's own message
   (stderr tail or its result) and a login hint when it looks like one,
   `Done`;
4. stores the session ID and running totals under the project's `.ferrite/`
   directory in `claude-code-session.json`, `codex-session.json` or
   `gemini-session.json`. The next send resumes it. `reset()` (New
   chat) forgets it. A session the CLI no longer knows is retried once as a
   new session.

**Step limit** (`max_steps`, 60 tool calls per message): the MCP server
counts every call of the send (`StepBudget`); a call past the limit is not
run or asked about and gets the error result "Not run: this message's step
limit (N steps) is reached. Stop now: summarise what you did, what works,
and what's next; the person can say continue." The send then ends as
`RequestBudget` with the notice "Step limit reached (N steps) — type
continue to go on". A CLI that makes `STEP_GRACE` (5) more calls anyway is
stopped like Stop (Codex has no turn limit of its own); Claude Code also
gets `--max-turns` at the limit + 10 as a backstop (`error_max_turns` is
`RequestBudget` too; a turn without a tool call ends the run, so turns
never outnumber calls by more than one).

**Summarising sooner** (`compact_at_tokens`, 160 000; 0: the CLI's own):
Claude Code gets `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (its minimum is 100 000,
so smaller values are raised; it compacts a little before the window is
full, keeping room for its output), Codex `-c
model_auto_compact_token_limit=N`. Compaction replaces the history (hidden
thinking, file contents, screenshots) with a summary: each later request
re-reads far less, at the price of detail from before the summary.

**Claude Code** runs as:

```text
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --tools "" --strict-mcp-config
  --mcp-config <project>/.ferrite/claude-mcp-<random>.json
  --allowedTools mcp__ferrite__* --permission-mode dontAsk --permission-prompts none
  --setting-sources project,local --disable-slash-commands
  --system-prompt <the designer prompt + a note on mcp__ferrite__ names>
  --max-turns <max_steps + 10> [--model M (default opus)] [--effort E]
  [--resume <session id>]          (--model / --effort also on a resume)
```

with `CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS=0`,
`CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` and
`CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT=0` (a long run or an approval the user
is still thinking about must not move to the background, where `-p` loses
its result, or time out), `CLAUDE_CODE_AUTO_COMPACT_WINDOW=<compact_at_tokens>`
(unless 0) and without `ANTHROPIC_API_KEY` (it would replace
the subscription login). No built-in tools, no other MCP servers, no user
settings, plugins or hooks; Ferrite's tools are pre-allowed (the approval
happens in Ferrite), anything else is denied without a prompt. The MCP
config (URL and `Authorization: Bearer` header) is a 0600 file in
`.ferrite/`, created exclusively without following links and deleted when
the send ends (never on the command line, where `ps` shows it). The message
goes in as one stream-json user message; stdin is closed after the `result`
event so the CLI exits. `--system-prompt` (not `--append-system-prompt`):
Claude Code's default prompt is written for its own coding tools, which are
all switched off here; replacing it gives the model the same instructions as
the API backend and spends none of the plan's context on tools that don't
exist. Parsed: `system` (`init`: session id, model, the ferrite server's
status; `api_retry`, `compact_boundary`, `permission_denied`,
`informational`), `stream_event` (`message_start`/`delta`/`stop`,
`content_block_*`: text, thinking, tool input), `assistant` (used when no
partial events came, deduplicated by message id), `user` (results of tools
that are not Ferrite's), `result` (`is_error`, `subtype`, `stop_reason`,
`total_cost_usd`, `permission_denials`, `errors`), `rate_limit_event`,
`auth_status`. `total_cost_usd` is shown as "API-equivalent, not billed".

**Codex** runs as (new thread / follow-up):

```text
codex exec --json --skip-git-repo-check --ignore-user-config --ignore-rules -C <project>
  -c sandbox_mode="read-only" -c approval_policy="never" -c web_search="disabled"
  -c mcp_servers.ferrite.url="http://127.0.0.1:PORT/mcp"
  -c mcp_servers.ferrite.bearer_token_env_var="FERRITE_MCP_TOKEN"
  -c mcp_servers.ferrite.default_tools_approval_mode="approve"
  -c mcp_servers.ferrite.tool_timeout_sec=86400 -c mcp_servers.ferrite.startup_timeout_sec=30
  -c mcp_servers.ferrite.required=true -c developer_instructions="<the designer prompt>"
  [-c model_auto_compact_token_limit=N] [-c model_reasoning_effort="E"]
  --disable shell_tool --disable unified_exec ... [-m M] -
codex exec resume --json ... (same, without -C; run in the project) <thread id> -
```

with the token only in the child's `FERRITE_MCP_TOKEN` and without
`OPENAI_API_KEY` / `CODEX_API_KEY`. `--ignore-user-config` keeps the
user's `~/.codex/config.toml` out (its MCP servers, plugins, model and
approval settings; the login in `CODEX_HOME` is still used). The shell is
switched off (`--disable shell_tool`, `unified_exec`) and, should a
command still run, the sandbox is read-only and nothing is escalated. Also
switched off when this Codex lists them (`codex features list`, so an
unknown name never breaks a run): apps (connectors), plugins, memories,
sub-agents, image generation, browser and computer use, goals, hooks, the
shared background daemon. Ferrite's tools are pre-approved for Codex
(`approve`): exec mode cannot answer a prompt, and Ferrite asks the user
itself. `developer_instructions` (not `model_instructions_file`) adds the
designer prompt and keeps Codex's model-specific base instructions, which
define its tool-calling. Parsed: `thread.started`, `turn.started`,
`turn.completed` (usage; `cached_input_tokens` is counted as part of
`input_tokens`), `turn.failed`, `error`, `item.*` for `agent_message`,
`reasoning`, `command_execution` / `file_change` / other servers'
`mcp_tool_call` / `web_search` (shown as cards), `todo_list`, `error`.

**Handoff**: when the project has an API conversation
(`.ferrite/conversation.json`) and no CLI session yet, the first message
carries the text of the person's and the designer's messages (no tool
inputs, results, reasoning or images; the newest that fit in 20,000
characters) with an instruction to read DESIGN.md and call project_info
first, so "carry on" works. It happens once (New chat skips it).

**Stop** cancels the server's token (a running tool stops at the next
frame, later calls are refused, a pending approval is answered "no") and
sends SIGINT to the CLI's process group, SIGTERM after 2 s and SIGKILL
after 4 s. Tool cards that were still running are closed as "stopped".

## Costs and privacy

Selecting Claude API sends data to Anthropic and costs money (billed
to the API key's account). Sent with every request: the system prompt, the
tool definitions, and the whole conversation so far: your messages, the
model's replies (including its reasoning blocks), every tool input and
tool result. Tool results contain what the tools read: project files that
were read or listed, assembler output, memory dumps, screen text and
screenshots (PNG) of the emulated machine. Nothing else from the disk is
sent; the tools cannot read outside the project directory. Requests with
`fallbacks` may be re-run on another Claude model server-side.

The other hosted API routes send the conversation and tool results to the selected provider. Ferrite reports the token counts returned by the model and enforces the request limit. The provider handles billing. Local routes contact the chosen loopback port directly. Ollama checks local model metadata before transmitting the prompt. The Studio keeps each Chat Completions endpoint’s history in its own project file.

On Claude API the running cost is an estimate from list prices (Claude Opus 5.5:
$4 / $20 per million input/output tokens, $5 cache writes, $0.20 cache
reads); prompt caching makes the repeated prefix cheap. The per-message
budget (default $5) and request limit stop runaway loops. The MCP server
itself sends nothing anywhere: the MCP client (Claude Code / Desktop)
decides what reaches its model.

With the CLI backends the same data (messages, tool inputs and results,
screenshots) goes to Anthropic through Claude Code or to OpenAI through
Codex, under the user's login, and counts against their plan's usage
limits instead of being billed to a key. Ferrite shows tokens and model
turns; Claude Code's `total_cost_usd` is its estimate at API prices for
the whole session ("API-equivalent, not billed"). The handoff sends the
earlier API conversation's text once.

## Tests

`cargo test -p ferrite-ai` (about 2 s after building):

* `tests/tools.rs`: the tools on the real emulator and build chain:
  `type_text "PRINT 2+2"` -> `screen_text` shows 4 (48K, and 128 BASIC
  through the menu); a FOR/NEXT program; new_project (minimal) -> assemble
  (listing, symbols) -> build -> run_build (entry reached, the screenshot
  shows the yellow title and the cyan player), the player moves with P,
  frame_budget (50 frames, 0 without HALT, busy between 0.5 % and 30 %),
  debug_run at a label, step, memory, disassembly, save/restore state; the
  kit template builds and runs (or falls back, and says so); assembler
  errors located in included files; graphics (.scr, sprites with
  pre-shifts, tiles, font, kit glyph planes, all assembled back); music
  example/check/preview/export; beeper effects: presets, set/preview (WAV)
  /export, then a program that includes `sound/beeper.asm` is assembled and
  run, a port watchpoint sees the OUTs to 0xFE, and the number of OUTs on
  the emulator equals zx-music's model exactly (both speaker levels seen);
  file tools and approval classification; strict schemas. `call_routine`
  on tiny assembled routines: add two numbers (exact 31 T-states, A and a
  watched variable), a word poke, writing to the screen (rows/cells and a
  16x16 crop), a loop past the limit, HALT with DI, a jump to 0, HALT with
  interrupts on (returns), stack depth, bad registers / SP refused, the
  machine identical afterwards (CPU, memory, frame and T-state), and
  `restore: false` keeping the effects with `before_call` undoing them;
  `routines` on the minimal template (contracts, data left out, filter,
  addresses after an assemble) and `call_routine assemble: true`.
  `run_tests` on a new kit project: the Kit's tests pass with their exact
  costs and the shared machine is untouched; a wrong expectation (file and
  filter) shows `HL: expected 5800 (22528), got 5845 (22597)`; a missing
  PNG snapshot fails, needs a CreateFile approval with `update_snapshots`,
  is written, then passes.
* `tests/c_project.rs`: a C project (assemble with C lines in the
  listing, build, run_build, errors at the C line) and a C project on a
  small Kit: `compile` (listing of a function and of a line, its
  contract), `routines` (kit.h prototypes, compiled functions), `build`
  writing `kit.h`, `call_routine args` on a contract routine (by name, a
  flag result true and false), on a C function with stack arguments, and
  an unknown parameter; a BASIC project on the Kit (`compile` of a SUB,
  `routines` with kit.bas DECLAREs and BASIC functions, `call_routine` on
  a FUNCTION and a STDCALL one).
* `tests/paths.rs`: `..`, absolute, `~`, drive, backslash, NUL, the
  reserved directory; symlinks to outside files and directories, and to
  inside, through every file-taking tool and INCBIN.
* `tests/mcp.rs`: rmcp's client against the `ferrite-mcp` binary over
  stdio (list tools, schemas and annotations, type_text, a screenshot as
  image content, error results, a whole game through run_build) and the
  in-process HTTP server (tool call with an image, shared workspace, a
  browser Origin refused).
* `tests/cli.rs`: the CLI backends against a mock CLI (`tests/mock_cli.py`,
  installed as `claude` / `codex`; skipped without `python3`) that checks
  its arguments, cwd, process group and the 0600 MCP config, prints
  fixture JSONL in the documented shapes (lines split mid-way) and calls
  Ferrite's MCP server over HTTP with the token it was given: tool cards
  with a screenshot thumbnail, a file write refused by the approval
  policy (not written), usage and the API-equivalent figure, stdin closed
  after the result, resume with `--resume` / `exec resume`, New chat, the
  handoff transcript (no tool payloads, capped), a vanished session
  retried fresh, "not logged in" with the login hint for both CLIs, a
  missing CLI, and Stop during an approved long run (the CLI and its
  grandchild are gone within seconds); `--model opus`, `--max-turns` and
  `CLAUDE_CODE_AUTO_COMPACT_WINDOW` / `model_auto_compact_token_limit`,
  `--model`/`--effort` per message on the same `--resume` session (Quick,
  Deep, Claude Code's default: no flags) and `-m` / `model_reasoning_effort`
  on `exec resume` (the mock records them and rejects an unknown effort),
  usage after each request with the context size, `Steps` per call, the
  step limit through the real MCP server (calls past it not run or asked
  about, the wrap-up kept, `RequestBudget`) and a CLI stopped after the
  grace calls. The parsers have unit tests with
  fixtures of both formats (`designer::cli`).
* `tests/mcp.rs` also covers the approval hook, the activity sink and the
  stop token over HTTP with rmcp's client.
* `tests/designer.rs`: a local mock of the Messages API replaying scripted
  SSE streams and asserting the exact requests: headers, model, thinking,
  effort, fallbacks, compaction, tools with `eager_input_streaming`,
  `cache_control` placement, history with signatures; a tool loop with
  `input_json_delta` fragments, two parallel calls answered in one message
  and a screenshot image block; truncated JSON at `max_tokens`, malformed
  JSON and schema errors (not run); 429 with retry-after, 529, 500, then
  success; a mid-stream error; 400 and network errors; refusal (before and
  mid-loop); pause_turn; a fallback block with per-attempt pricing; cancel
  during a stream and during a long tool run; save/resume and the
  `drop_block` path; cost and request budgets with the system note;
  approval denials; OAuth headers; `Send`; a model and effort switch
  between sends on the same session (history and signatures kept, the
  cache-miss notice).
* The opt-in Ollama smoke test uses a disposable project and asks the model to read back a marker with a Ferrite tool. Start Ollama with an installed tool-calling model, then run `FERRITE_OLLAMA_MODEL=qwen3:8b cargo test -p ferrite-ai --test live local_ollama_reads_project -- --ignored`.
* The separate opt-in Claude smoke test sends data to Anthropic and incurs API charges. With a configured Anthropic API key, run `FERRITE_AI_LIVE=1 cargo test -p ferrite-ai --test live live_smoke -- --ignored --nocapture`.

## Known gaps

* The CLI backends are not verified against the real CLIs (by design: a
  run spends the user's plan). Verified locally: the flags exist in
  `claude --help` (2.1.325) and `codex --help` / `codex exec --help` /
  `codex features list` (0.169.0); in Claude Code 2.1.337's binary,
  `--max-turns` (hidden in `--help`; `error_max_turns`) and
  `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (minimum 100k; below it is raised); in
  Codex 0.173's binary, `model_auto_compact_token_limit`, and that `exec
  --json` has no per-request usage event. Not seen live: that
  `--max-turns` counts only this run's turns when a session is resumed, that
  the compact window applies in `-p` mode with `--setting-sources
  project,local`, and that the `-c` compaction key applies with
  `--ignore-user-config`. Taken from the documentation and not yet
  seen live: the exact stream-json and `exec --json` lines (parsers ignore
  what they don't know), that `--setting-sources project,local` keeps the
  subscription login working, that `--allowedTools mcp__ferrite__*` with
  `dontAsk` lets every Ferrite call through, that `-c` overrides apply with
  `--ignore-user-config`, the `approve` approval mode in exec mode, that
  Codex passes MCP image results (screenshots) to its model, whether
  `codex exec` routes through an already running Codex app-server daemon
  (then Stop might not end the turn on Codex's side), the wording of "not
  logged in" and "session not found" errors (hint and fresh-retry
  heuristics), and Codex's `model_reasoning_effort` accepting xhigh/max
  for the chosen model. Speed modes: `--model`/`--effort` on a `--resume`
  run and `-m`/`model_reasoning_effort` on `exec resume` are in the CLIs'
  `--help` (Claude Code 2.1.337, Codex 0.173.0) and pass the mock; not
  seen live: that Claude Code really switches the model of a resumed
  session (its help says `--model` is for "the current session"), how much
  of the conversation it re-reads after the switch, and which efforts a
  Codex model takes.

* Not verified against the live API (by design: that needs the owner's
  approval). The request shapes follow the API documentation; the
  combination of compaction, fallbacks and top-level caching in one request
  and the streaming form of compaction blocks are the least certain parts.
* `type_text` handles the 48K keyword keyboard and 128 BASIC, not the
  +2A/+3 menus' special cases or the 48K graphics mode.
* The kit template uses only the kit's core, screen, input and util
  modules; sprites, background and sound need the EQUs their headers
  list (the template lists them commented out).

## Security notes

* File access is confined to the project folder: `..`, absolute paths,
  drive letters and every symbolic link are refused; files are opened with
  `O_NOFOLLOW` on the path that was checked, and writes go through a
  randomly named temporary file created exclusively, then renamed (a link
  planted in a project can't redirect a write). A process that can already
  change the project folder while a tool runs could still race a directory
  swap between the check and the open; that requires write access to your
  files as your user. Reads are capped at 64 MB, writes at 1 MB.
* The designer asks before writing files and before long runs, enforced
  where tools are dispatched (not only in the UI). Reading project files
  is not gated: anything in the project may be read and sent to Anthropic
  when you use the designer, so don't keep secrets in a game project.
  The standalone MCP server (`ferrite-mcp`) has no approval hook: an MCP
  client (Claude Code) asks you before tool calls. The app's server for the
  CLI backends uses the designer's approval hook (`with_approval`).
* The CLI backends give the CLI only Ferrite's tools: Claude Code's
  built-in tools are off, other MCP servers and user settings are not
  loaded, anything but `mcp__ferrite__*` is denied; Codex's shell and other
  outside-acting features are off, its sandbox is read-only and the user's
  config (MCP servers, plugins) is not read. Their MCP server listens on
  127.0.0.1 with a fresh token per message (in a 0600 file for Claude Code,
  in the child's environment for Codex), and stops when the message ends.
  Nothing in `~/.claude` or `~/.codex` is changed.
* The only network traffic is to the configured API endpoint
  (`https://api.anthropic.com` by default; a project file cannot change it).
  The API key is read from the environment, the OS keyring or
  `ant auth print-credentials` (the `ant` found on your `PATH`); it is never
  logged or saved in the conversation file.
* Files the tools load (tapes, snapshots, RZX, zips) are parsed with size
  limits, so a crafted file is rejected instead of exhausting memory.
