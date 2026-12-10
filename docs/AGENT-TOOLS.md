# How a coding agent sees and drives Ferrite

The [Ferrite AI operator guide](studio/AI-REFERENCE.md) covers scope, permission, guest versus host evidence and two runnable learning loops. The packaged `AI-REFERENCE.md` is the same document. Standalone MCP clients can call `read_manual({"topic":"studio"})` to read it.

Ferrite (/root/thingy/ferrite) is a Rust/Vulkan/egui ZX Spectrum emulator and game studio:
- a cycle-exact emulator;
- the zxc C and BASIC compilers;
- the Z80 Game Kit (games/kit);
- an AI designer (crates/ferrite-ai) with 67 tools;
- an MCP server;
- a Debug Adapter;
- headless UI rendering and UI scripts;
- robot playtesting, a profiler, a study tool and a crash explainer.

This file says how you, the agent, can **see the app and the emulator's screen** and drive them without a person.

**Read first:** `AGENTS.md`, then `docs/HANDOVER.md` section 0, which lists the current jobs E-J, what's running and what's next.

## 0. The binaries

- **The user's studio:** `target/agent-dock/release/ferrite`, plus `ferrite-mcp`.
  - **Only rebuild it, never anything else:** `cd crates/ferrite && CARGO_TARGET_DIR=/root/thingy/ferrite/target/agent-dock nice -n 10 cargo build --release -j 4`.
- **The fast build, the one the user normally runs:** `target/agent-fast/x86_64-unknown-linux-gnu/release/ferrite`. Rebuild it after every studio change. It is PGO, full LTO and x86-64-v2, stripped, 40.7 MB.
  - Rebuild it with `tmp/pgo/size.sh`; the recipe is in `tools/package/README.md`.
  - The user chose **no** `panic=abort`.
- **The studio crate is its own workspace and a binary only:** `cd crates/ferrite && cargo test --bins`.
- **Use your own build folders:** `CARGO_TARGET_DIR=/root/thingy/ferrite/target/<yours>`, `nice -n 10`. At most two heavy jobs (`-j 8`); others `-j 4`.

## 1. See the app's window, headless (no desktop window)

```
ferrite --headless --test-ui --frames 300 --size 1600x1000 \
        --model 128k --filter pal --screenshot /tmp/x/shot.png games/showcase/glimmerwood.tap
```
- **The outputs:** `shot.png` is the emulator's framebuffer. `shot-gpu.png` is the GPU read-back of the whole rendered window: menu bar, statistics overlay, filters, CRT and bezel. **Look at the PNGs.**
- `--test-ui` shows the menus and overlay. `--filter sharp|smooth|crt|pal`. `--pattern NAME` renders a display test pattern. Run `ferrite --help` for the available patterns.
- **Windowed smoke test:** `--exit-after N [--resize-test]`. It opens a real window on the user's desktop, so don't, unless asked.

### UI scripts: click through the real UI, deterministically

`ferrite --headless --test-ui --script FILE`. Each UI frame is one emulated frame, and time is counted in frames. Widgets are found by the text they paint. The commands are documented at the top of `crates/ferrite/src/script.rs`:
```
menu "Video > Picture settings"      click "Beam and light"     click picture
key F5 | key Ctrl+S                  type "10 PRINT 1\n"        wait 50
wait-until "Built in" 300            drag 400,780 900,780 20    tab debugger
shot NAME [picture|central|window|dock:left|...] [half]
expect text "…" | expect no-text "…" | expect visible TAB | expect mode studio|play
expect spectrum-key P | expect focus spectrum|tool | expect mouse-blocked
```
For a scripted Music or Graphics file open, use `dialog open "song.pt3"` immediately before clicking the Open control. For an export, use `dialog save "out.wav"` before clicking its Save or Export control. Paths resolve from the script directory. An unmatched answer fails the script.

The unit tests run the same scripts without a GPU (`Harness` in script.rs). Use this to reproduce UI bugs, like the menus that closed on any click, which were fixed with `ui::settings_menu_button`, and to prove the fixes.

## 2. See and drive the emulator: the MCP server (67 tools)

```
target/agent-dock/release/ferrite-mcp --project /root/thingy/ferrite/games/tideway --model 128k
#   stdio MCP by default; --http PORT serves http://127.0.0.1:PORT/mcp with a bearer token
#   (loopback only). File tools are confined to --project. --kit DIR = the Game Kit sources.
```
**To give Codex these tools,** the user (not the agent: never edit `~/.codex`) adds this to `~/.codex/config.toml`:
```toml
[mcp_servers.ferrite]
command = "/root/thingy/ferrite/target/agent-dock/release/ferrite-mcp"
args = ["--project", "/root/thingy/ferrite/games/tideway", "--model", "128k"]
```

The tools, by group (the registry is `crates/ferrite-ai/src/tools/*.rs`):

| Group | Tools |
|---|---|
| Studio and reference | `studio_view` (main Ferrite window attached to this Designer turn), `read_manual` (list bundled manuals or read a topic by line) |
| **machine** | `screenshot` (PNG 352x296 with border), `screen_text`, `run_frames` (hold keys or joystick; `screenshot=true` returns the final screen), `type_text`, `step`, `registers`, `read_memory`, `write_memory`, `disassemble`, `debug_run` (breakpoints at file:line), `save_state`, `restore_state`, `machine_reset`, `load_file` (.tap .tzx .z80 .sna .szx .dsk .rom), `set_speed`, `frame_budget`, `machine_hint` |
| build | `new_project`, `project_info`, `build`, `run_build` (build and run your game), `compile`, `assemble` |
| files | `list_files`, `read_file`, `write_file`, `patch_file` |
| source | `variables` (typed variables at a stop) |
| history (rewind) | `history_seek`, `who_wrote`, `write_history` |
| crash and play | `explain_crash`, `who_wrote_at`, `source_of`, `play_report`, `playtest_findings` |
| perf and memory | `performance`, `memory_map` |
| routines and tests | `routines`, `call_routine`, `run_tests` |
| graphics | `gfx_list`, `gfx_read`, `gfx_render`, `gfx_critique`, `gfx_propose`, `gfx_edit`, `gfx_pixel_info`, `convert_image`, `make_graphics`, `make_map`, `make_iso_room` |
| colour | `clash_report`, `propose_colour_plan`, `ulaplus_palette` |
| animation | `make_cycle`, `make_inbetweens`, `smooth_path`, `formation`, `critique_animation` |
| sound | `music`, `sound_effect` |
| study | `study_summary`, `explain_routine`, `find_counters` |

**A typical loop to see the game:** `run_build`, then `run_frames` (hold keys, `screenshot=true`), then look at the image, then `registers` or `read_memory` if something is off, then `history_seek` and `who_wrote` to find who corrupted a byte.

**No live AI model calls without the user's approval.** The tools themselves are local and fine.

## 3. Source-level debugging: the Debug Adapter (DAP)

- **What it is:** `ferrite --dap` serves the Debug Adapter Protocol on stdin/stdout (`docs/studio/DAP.md`). It has breakpoints at `file:line` with conditions in the source language, data breakpoints, line stepping, the call stack with arguments and typed variables, in asm, C and BASIC, including 128K banked code.
- **Launch arguments:** `program` (a project folder, its `ferrite-game.toml`, or a tape or snapshot with its `.fdbg`), `machine` (`48k`, `128k`, `+2`, `+2A`, `+3`, `pentagon`) and `stopOnEntry`.
- **Who uses it:** VS Code, nvim-dap and Zed. An agent can script it by writing DAP JSON to stdin. It exits on `disconnect` or when stdin closes.

## 4. Headless command lines (no window), for evidence

| Command | What it gives |
|---|---|
| `--playtest PATH --runs N --minutes M --machines 48k,128k [--policies …] --seed S --threads 4 --out DIR` | Robot players. Findings, replays and `report.html`/`report.md`. |
| `--perf-replay FILE` (.fzr or .rzx), `--perf-report DIR` | The game loop, the worst updates, and time per routine. |
| `--study FILE --study-out DIR` | Generate a labelled listing and check that it reassembles. Add `--session FILE.fzr` to study a recording, or configure the automated player with `--study-seconds`, `--study-policy` and `--study-seed`. |
| `--test-project DIR [--measure] [--test-filter T]` | The project's Z80 unit tests (`tests/*.toml`). `--measure` prints T-states against `;@ cost`. |
| `--release DIR --release-outputs web,play,divmmc,inlay\|none` | The release: tap, tzx, wav, +3 disk and TR-DOS disk, each loaded and checked; the web page; `play` makes the page playable (the wasm emulator). It writes into `DIR/release/<date>`; move it to `tmp/`. |
| `--detect [--json] FILES` | What files are: tapes, snapshots, disks. |

- **Sound is never played on the speakers.** Render it and analyse it. The ferrite-games tests capture audio; for example, `TIDEWAY_SOUND_OUT=dir cargo test --release -p ferrite-games --test tideway -- --ignored` writes WAVs and per-frame AY CSVs. `tmp/tideway-sound/analyse.py` makes pitch tracks.
- **Screenshots of games:** the ferrite-games tests write them (goldens and shots), for example to `tmp/tideway-speed/after/`.

## 5. The web port, and seeing it in a browser

- **The web port:** `ports/web` (the wasm emulator; `./build.sh` makes `dist/`).
- **The browser:** headless Chrome is `/usr/bin/google-chrome-beta --headless=new --no-sandbox --mute-audio --user-data-dir=<scratch>`. **Always offline:** `unshare -n sh -c 'ip link set lo up && …'`.
- **The page tests:** `node ports/web/tests/release.test.mjs RELEASE/web`, and `ports/web/tests/release-browser.mjs RELEASE/web OUT PROFILE`, which takes screenshots: page, click Play, reach the entry, model switch reloads the game.

## 6. The checks before you say "done"

- **The full check:** `tools/verify-all.sh [OUTDIR]`, about 30 min. It runs the compilers with `ZXC_NEXT` 1 and 0, `fuzz_10000`, the emulator, every game, the studio libraries, `cargo test --bins`, and a `cmp` of the Glimmerwood release tapes. Its summary goes to `OUTDIR/summary.txt`.
- **`kit1_identity`** is `crates/ferrite-games/tests/kit1_identity.rs`. Kit 1 programs must stay byte-identical.
- **Goldens:** re-bless only timing-only shifts, backed up and listed. Anything else needs the user's OK.
- **Verify agents' claims yourself:** rerun the key tests and look at the screenshots.

## 7. Hard rules (the full list is HANDOVER section 4)

- **Nothing leaves the machine.** No publishing, uploading, issues or PRs without the user's explicit request in that message. No network downloads without a yes.
- **Git:** a private repo, `JavaPerformance/ferrite`. Commit or push only when the user asks.
- **Never touch:** `/root/Downloads`, `/root/ferrite-games`, `~/.config/ferrite`, `~/.local/share/ferrite`, editor configs, or `~/.codex`. Never write to a USB stick without confirmation. Never kill the user's ferrite, claude, codex, emerge or Chrome processes.
- **Clean room:** never read zxbc source. No bundled third-party ROMs (Amstrad's are allowed). Original designs only. **No audio on the speakers.**
- **Game work is paused,** except what the user names. Recently that was Glimmerwood, Tideway, and the 48K sprite work.
- **The user runs the studio from the live tree:** keep the tree compiling at every moment. Work in a scratch copy and copy back once it builds and passes.

## 8. State at 01:40 on 2026-12-09

- **Committed and pushed:** `9966835`.
- **Uncommitted and verified:** register allocation round 2; the Glimmerwood polish and its new tapes; the web page fixes (best model, a model switch reloads the game); the menu fix; the zx-study test fix; Tideway's speed (−10-13 % an update) and sound (engine with gears, doppler, screech); the PGO recipe; the docs.
  - The last full check passed at 23:58, before the Tideway work. Tideway's own gates (games 288) passed after it.
- **Job J completed December 9.** The regular and fast Studio builds both passed the healthy tape-start and genuine-crash UI checks. See [S8](studio/S8.md) for the detector's scope and [the local verification record](../tmp/job-j-verify-RlDC5a/README.md) for the test logs and screenshots.
- **Next** (HANDOVER section 0):
  - road_draw's single-pass runs, for Tideway at 12.5 updates a second;
  - register allocation round 3 (hoisting);
  - the 48K sprite savings;
  - C data sections (needs a go-ahead);
  - part B leftovers;
  - the ESP32 target.
