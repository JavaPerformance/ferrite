# Instructions for coding agents (Codex, Claude, others)

Start with the [Ferrite AI operator guide](docs/studio/AI-REFERENCE.md) for project and host workflows, screenshots, hardware and consent.

For the current release, read the [release notes](RELEASE-NOTES.md) and [qualification record](docs/RELEASE-QUALIFICATION.md). The [package guide](tools/package/README.md) explains how to build the desktop archives and the [walkthroughs](tools/qualification/README.md) exercise an extracted package. [Agent tools](docs/AGENT-TOOLS.md) covers running, observing and debugging Ferrite locally.

[Engineering handover](docs/HANDOVER.md) and [roadmap](docs/ROADMAP.md) retain the dated development decisions and measurements. Section 4 of the handover records standing project rules.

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
