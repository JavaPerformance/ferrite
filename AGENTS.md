# Instructions for coding agents (Codex, Claude, others)

Start with the [Ferrite AI operator guide](docs/studio/AI-REFERENCE.md) for project and host workflows, screenshots, hardware and consent.

**Read `docs/HANDOVER.md`, section 0 (the state when Claude stopped, and the jobs that were running).** It holds the current state, where every
plan and spec lives, how to build, test and take screenshots, how work
has been run, and what is left. Then read `docs/ROADMAP.md`, and **`docs/AGENT-TOOLS.md`: how to see the app and the emulator screen headless, the MCP tool reference, the Debug Adapter, UI scripts and the headless command lines.**

The hard rules, in short (the full list is in HANDOVER.md, section 4):

* **Nothing leaves this machine.**
  * Never publish, upload or post anything without the user's explicit
    request in that message.
  * No network downloads without an explicit yes.
  * No live AI API calls without approval.
* **Git:** a private GitHub repository, `JavaPerformance/ferrite` (created
  2026-12-08 at the user's request). Commit or push only when the user asks,
  and keep it private unless the user says otherwise.
* **Never modify:**
  * `/root/Downloads`, `/root/ferrite-games`, `~/.config/ferrite`,
    `~/.local/share/ferrite`, or the user's editor configs;
  * a USB stick, without the user confirming that write.
* **Never kill the user's `ferrite`, `claude`, `codex` or `emerge`
  processes.** `target/agent-dock` is the user's own studio build: only
  rebuild it.
* **Clean room and content:**
  * never read zxbc source;
  * no bundled third-party ROMs or firmware (the Amstrad ROMs in `roms/`
    are allowed);
  * original designs only;
  * no audio on the speakers.
* **Byte-identity:** `games/showcase/glimmerwood.{tap,tzx}` stay
  byte-identical, and so does the `kit1_identity` test (`crates/ferrite-games/tests/kit1_identity.rs`). Goldens may be re-blessed
  only for timing-only shifts, backed up and listed; anything else needs
  the user's OK.
* **Game scope (9 December 2026).** The user resumed work on the twenty original
  anthology projects. Start at [the collection index](games/anthology/README.md).
  They deferred the original steered 48K five-ball-plus-ship sprite workload.
  Preserve its benchmark, workload and qualification record.
* **CPU and disk:**
  * at most two heavy jobs (`-j 8`), others `-j 4`, all under
    `nice -n 10`;
  * each job its own `CARGO_TARGET_DIR`; delete `*/incremental`
    afterwards;
  * leave no background processes;
  * time-box work and report.
* **The studio crate** (`crates/ferrite`) is its own workspace, and a
  binary only: `cd crates/ferrite && cargo test --bins`.
* **The full check:** `tools/verify-all.sh`.
