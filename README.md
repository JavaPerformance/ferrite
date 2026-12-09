# Ferrite

A ZX Spectrum emulator and game studio written in Rust: cycle-timed
emulation and Vulkan rendering. The desktop application runs on Linux. Windows
cross-builds and macOS packaging are described in [the platform notes](tools/package/README.md).
Games can also run in the web player. The ESP32-S3 port has been exercised in QEMU.

Machines: 16K, 48K, 128K, +2, +2A, +3, Pentagon 128, Timex TC2048 (Amstrad
ROMs included; Amstrad permits their distribution, see
`roms/README.copyright`).

* **Timing and display.** The ULA draws each 8-pixel column as the beam reaches
  it. The verification table below names the CPU suites and the 48K, 128K and
  +3 screen comparisons, including the observed differences.
* **Execution modes** include frame-paced emulation, fast-forward and an optional
  LLVM recompiler. Typed-in BASIC can be compiled to native code with the LLVM feature.
* **Broad**: tapes (TAP, TZX, CSW, PZX, WAV), snapshots, RZX, +3 and TR-DOS
  disks, DivMMC/esxDOS, Interface 1 and Microdrives, AY and TurboSound,
  ULAplus, Timex modes, printers, light guns, rollback netplay.
* **A studio**: assembler and debugger, graphics, AY tracker and beeper
  effects, a build pipeline with ZX0 and turbo loaders, live reload, a game
  engine and an original game made with all of it, and an AI game designer.

## Quick start

To build and steer your first game, open the [programmer’s guide](docs/PROGRAMMERS-GUIDE.md).
In the desktop packages the complete guide is `Programmers-Guide.html`.

```sh
cd crates/ferrite && cargo run --release -- game.tzx      # the desktop app
cargo test --release                                       # the emulation crates
cargo run -p zx --release --example shot -- --frames 500 --shot 500:out.png game.tzx   # headless
```

The desktop app has the game library (Ctrl+L), the studio windows (Tools)
and the AI designer (Tools > AI game designer). While you code, Ctrl+`
(View > Swap screen and Editor) puts the Editor in the centre and the game
in a live view at the top of the left dock; again: back. Optional features:
`--features llvm` adds the warp engine and native BASIC (needs LLVM 22, see
`.cargo/config.toml`); `--no-default-features` drops the network features
(library, AI designer).

## Layout

| Path | What |
|---|---|
| `crates/z80` | Z80 CPU. The bus owns the clock: every memory/IO/internal cycle is a `Bus` call in real-chip order, so contention is exact. Pluggable fast engines for turbo mode. |
| `crates/zx` | The machines: paging, per-model contention, the ULA picture, floating bus, AY, ULAplus, Timex, joysticks, mouse, tape deck with ROM traps and loader acceleration, +3 drives, snapshots (.sna, .z80, .szx), RZX, .pok, save states, .zip, debugger core. |
| `crates/zx-sound` | Band-limited synthesis (windowed-sinc BLEP) and the AY-3-8912 / YM2149. |
| `crates/zx-tape` | TAP, TZX 1.20 (all blocks), CSW, PZX and WAV, played as an exact EAR signal. |
| `crates/zx-fdc`, `crates/zx-beta`, `crates/zx-divmmc`, `crates/zx-peripherals` | +3 µPD765A and DSK/EDSK; Beta 128 / TR-DOS; DivMMC / esxDOS; Interface 1 + Microdrives, ZX Printer, light guns (third-party firmware ROMs not included). |
| `crates/zx-netplay` | Two-player rollback netplay over UDP. |
| `crates/z80-asm`, `crates/zx-pack`, `crates/zx-gfx`, `crates/zx-music` | The studio libraries: assembler; ZX0 + TAP/TZX builder with turbo loaders; screens, sprites, tiles, fonts and image conversion; PT3 tracker, Z80 player and beeper effects. |
| `crates/z80-jit`, `crates/zx-basic` | LLVM recompiler ("warp") and the BASIC-to-native compiler (optional, LLVM 22). |
| `crates/zxc`, `crates/zxc-*` | The Ferrite compilers: C (`zxc-c`) and Boriel ZX BASIC (`zxc-basic`) through one IR and Z80 backend, with `;@` routine contracts, `.fdbg` debug info, the runtime and the Game Kit bindings (`kit.h`, `kit.bas`); `zxc` builds projects mixing C, BASIC and asm (docs/compilers). |
| `crates/zx-library` | Game library: ZXDB through the ZXInfo API; downloads only titles whose distribution is permitted. |
| `crates/zx-unit` | Z80 unit tests for game projects (`tests/*.toml`): call a routine with given registers and memory, check registers, flags, memory, screen and T-states. |
| `crates/ferrite-ai` | AI game designer: the tool registry, the `ferrite-mcp` MCP server, the Claude API agent loop and the Claude Code / Codex CLI backends. |
| `crates/ferrite` | The desktop application (winit, ash/Vulkan, cpal, gilrs, egui). A separate cargo workspace. |
| `games/kit`, `games/showcase`, `crates/ferrite-games` | The Ferrite Game Kit (Z80 engine), Glimmerwood, and their build/test harness. |
| `ports/web`, `ports/esp32` | WebAssembly PWA (also the Android/iOS version); the T-Display-S3 AMOLED port. |
| `tools/` | `compare_refs.py` (real-hardware comparisons), `package/` (release packages), `compat/` (real-software sweep). |

The emulation crates have no platform dependencies (only `miniz_oxide` for
zlib) and use no `unsafe`.

## How accurate it is

Measured, not claimed:

| Check | Result |
|---|---|
| FUSE Z80 tests (state and full bus-event log) | 1356 pass (11 documented FUSE simplifications) |
| SingleStepTests Z80 (1.6 million cases incl. per-T-state bus, Q, MEMPTR) | 100 % |
| ZEXDOC, ZEXALL | 67/67 each |
| Patrik Rak's z80test 1.2a on the emulated 48K (full, doc, flags, docflags, ccf, memptr) | all tests passed |
| ZX Spectrum Timing Tests 48K (R. & T. Butler; instruction timing, contention, floating bus) | 100 % pass |
| ULA 48 / ULA 128 / ULA 128E +3 tests (azesmbog) vs photos of real machines | pixel-identical |
| HALT2INT v3, HALT contention, IM0-2 (Woodmass) vs real-machine photos | pixel-identical (HALT2INT in both early and late ULA timing) |
| ULA Test 3 (Bobrowski, 2007 and 2011 versions) and ULA Test 3 Modified (Chris Smith; contended I/O vs floating bus): floating bus tables vs real-48K photos | pixel-identical (apart from the animated T-state counter) |
| Floating Spy v0.33 (Ramsoft): start screens on 48K and 128K, self tests on both | pixel-identical (one unexplained difference on the 128K start screen: a highlight box two cells narrower; the byte read matches) |
| +2A/+3 floating bus (Hikaru's test vs a real +2A photo; Woodmass's Float+3) | matches row for row (checked by hand; unit tests in `crates/zx/src/bus.rs`) |
| Patrik Rak's Timing Test v0.3, all 9 tests on 48K, 128K and +3 (27 photos) | pixel-identical |
| +2A/+3 paging tests (Woodmass) | all "found" = "expected" |
| RZX Archive recording (Horace Goes Skiing, 25 470 frames, made with Spectaculator) | plays to the end in sync (0 desyncs; Spectaculator counts `DD CB`/`FD CB` as one fetch, handled) |

The third-party tests are not included here; `tools/compare_refs.py` explains
where to get them.

Details worth knowing:

* The border colour reaches the screen 4 T-states after the OUT's write on
  the 48K/128K and 6 on the +2A/+3 (calibrated against those photos).
* +2A/+3 contention: 1,0,7,6,5,4,3,2 from T-state 14361, and the gate
  array holds the CPU one T-state more at the end of each line (measured
  by Patrik Rak's test on a real +3).
* "Late timings" (an option) moves the whole ULA one T-state later, as on
  some real 48K/128K boards.
* Tape loading uses a fast ROM trap for ordinary standard blocks. Custom
  loaders and 11 identified trap-sensitive recordings use the real signal.
  Loading through the ROM's edge loop is
  accelerated by skipping whole loop iterations with exactly the effect
  running them would have had (tested bit-identical).
* Tapes on the 128K models (128K, +2, +2A/+3, Pentagon): many 48K games
  crash when loaded from 128 BASIC, because they load over 0x5B00, where
  128 BASIC keeps its ROM-switching routine (Bowling 2000, Thanatos,
  Splat!). Real owners loaded those in "USR 0 mode": 48 BASIC with paging
  left unlocked. The setting *Tape > Tapes on 128K models* chooses: *Auto*
  (the default) loads in 128 BASIC when the tape's TZX hardware block says
  it uses the 128K, when a BASIC program on it uses PLAY, SPECTRUM or the
  RAM disk, when its code pages the 128K's memory (`LD BC,$7FFD`, BANK_M),
  or when the file name has a 128K tag such as `(48K-128K)`; otherwise in
  USR 0 mode (the hardware block's "does not run on the 128K" also picks
  USR 0). *128 BASIC* and *USR 0* force one mode. The load message says
  which mode was used and why; Machine > Reload in 128 BASIC / USR 0 mode
  loads the tape again the other way. Measured with `tools/compat` on 300
  random TOSEC tapes and the 336 tapes of the ZXDB sample: 32 tapes that
  failed in 128 BASIC work under Auto (by the sweep's classifier), none got
  worse when checked by screenshot, and no game lost its AY music.

## Beyond the real machine

* **Turbo and warp**: `set_cpu_speed(n)` gives the CPU n times the T-states
  per frame while picture, sound and interrupts stay at 50 Hz (one interrupt
  per frame at any speed). The fast engine is pluggable
  (`z80::fast::Engine`): the interpreter, or the LLVM recompiler
  (`z80-jit`), differential-fuzzed against the interpreter with zero
  differences in registers, memory, T-states and I/O; ZEXALL runs 8.8x
  faster under it.
* **BASIC to native** (`zx-basic`): a program typed into 48K BASIC runs as
  native code with a screen identical to the ROM's, 10^4 to 10^6 times
  faster (a PLOT Mandelbrot: instant instead of 16 minutes); optional exact
  ROM arithmetic.
* **Debugger**: conditional breakpoints (`A == 0 && (HL) > $80`), memory and
  port watchpoints, step over/out, run to, stepping backwards, trace log,
  profiler, memory access map, frame budget meter (busy / halted /
  contention per frame and per scanline).
* RZX playback/recording, .pok cheats, custom ROMs / Interface 2
  cartridges, TurboSound, Specdrum, Covox.
* **DivMMC** with esxDOS (bring your own firmware: the 8 KB ESXMMC.BIN):
  SD card images, or a card built from a folder of files; esxDOS 0.8.9
  boots, `.tapein` + LOAD "" works, the NMI browser works, writes go back
  into the image (tested).
* **Beta 128 / TR-DOS** (bring your own 16 KB TR-DOS ROM): WD1793 with real
  rotation and step timing; .trd, .scl, .fdi, .udi; TR-DOS 5.03 tested on
  the 48K and the Pentagon (CAT/LOAD/SAVE/FORMAT).
* **Interface 1** (bring your own 8 KB ROM): Microdrives (.mdr; FORMAT,
  SAVE *, CAT, LOAD *, ERASE through the real ROM) and RS232. **ZX Printer /
  Alphacom 32** (COPY, LPRINT, LLIST to PNG). **Light guns**: Magnum,
  Defender, Stack, Gunstick.
* **Netplay**: two players over UDP with GGPO-style rollback, state
  transfer, desync detection and automatic resync.
* **Game library**: search the ZXDB catalogue, then Play: Ferrite downloads
  a freely distributable title, picks the model, joystick and file, and
  loads it. Titles whose distribution isn't permitted are only linked.

## Game studio

The desktop distribution includes a 200-page illustrated Studio manual. Open **Help → Search Studio help** for task instructions or the PDF. For an editable starting point, open one of the [twenty original Spectrum games](games/anthology/README.md). Two useful first projects are the dual-language lift dispatcher in The Bell Below and the assembly printing press in The Carbon Exchange.

An AI client can read the same [Ferrite operator guide](docs/studio/AI-REFERENCE.md) from disk or with the local MCP call `read_manual({"topic":"studio"})`.

Everything needed to write a Spectrum game, in the app (Tools) and as
libraries:

* **Code**: Z80 assembler with listing and symbols, the debugger, and
  **live reload**: saving a source file re-assembles it and patches only the
  changed bytes into the running game.
* **Graphics**: photo/picture to Spectrum screen (standard, Timex hi-colour,
  ULAplus) with dithering and clash overlays; sprite, tile and font editors;
  every export is checked to assemble to exactly the same bytes.
* **Sound**: an AY tracker compatible with Pro Tracker 3 / Vortex Tracker II
  (byte-exact .pt3), a 1.9 KB Z80 player whose register writes match the
  preview exactly, and beeper effects whose speaker edges match the preview
  to the T-state.
* **Build**: a `ferrite-game.toml` manifest becomes a .tap or turbo .tzx with
  a BASIC loader, loading screen and ZX0-compressed blocks. Its `[hardware]`
  section (`ay`, `turbosound`, `ulaplus`, `mouse`, `joystick`) goes into the
  TZX hardware block.
* **Release**: the Project tab's **📦 Release** (or `ferrite --release DIR`)
  makes the .tap, the turbo .tzx, the tape as audio (.wav) and disks for the
  +3 (.dsk) and TR-DOS (.trd), loads each one in the emulator to check that
  the game starts, and puts them with a README in `DIR/release/<date>`.
* **Unit tests**: `tests/*.toml` in a project call one routine with given
  registers and memory and check its registers, flags, memory, screen and
  cost in T-states (`max_cost = 2500`), each from the same freshly loaded
  machine. Run them in the Project tab (Tests), headless with
  `ferrite --test-project DIR` (exit code 1 on a failure), or by the AI
  designer (`run_tests`). Format: [crates/zx-unit/README.md](crates/zx-unit/README.md).
* **Game Kit** (`games/kit`): IM2 frame sync, 128K double buffering, masked
  pre-shifted sprites, tile maps, all input methods, beeper and AY sound.

## AI game designer

`crates/ferrite-ai` gives an AI model 31 tools over one emulated machine
and a project folder: create a project from the Game Kit, read and write its
files, assemble, build, load and play the tape, press keys, take screenshots,
read the screen as text, check the frame budget, convert graphics, write
music and sound effects. `routines` lists the project's routines with their
header comments (inputs, outputs, clobbered registers, cost), and
`call_routine` tests one routine in one call (registers and memory in;
T-states, registers, flags, memory and screen changes out; the machine put
back afterwards). All file access is confined to the project folder.

* **With Claude Code (or any MCP client)**: `claude mcp add ferrite --
  /path/to/ferrite-mcp --project DIR` (stdio; `--http PORT` serves
  127.0.0.1 only, with a bearer token).
* **In the app**: Tools > AI game designer, a chat panel bound to the open
  game project, using the Claude API (default model `claude-opus-5-5`) with
  your own key (`ANTHROPIC_API_KEY` or the OS keyring). Nothing is sent until
  you press Send; messages, the project files the AI reads and screenshots
  are then sent to Anthropic and billed to your key. Per-message cost and
  request budgets, a Stop button, and approval prompts for file writes and
  long runs.
* **In the app, on your subscription**: the panel's *Brain* can instead be
  your logged-in **Claude Code** (`claude`, your Claude plan) or **Codex**
  (`codex`, your ChatGPT plan); no API key. Ferrite runs the CLI per message
  in the project folder with only Ferrite's tools (served over a
  per-message, token-protected MCP server on 127.0.0.1), the same approval
  prompts, tool cards, screenshots and Stop, and resumes the CLI's session
  next time; an earlier API conversation is handed over as text. Usage is
  shown as tokens and turns, updated after every model request, with the
  model that answered, the conversation's current size and the message's
  steps. Settings: `[ai] backend = "api" | "claude-code" | "codex"`, paths.
* **Speed modes**: a `Quick | Normal | Deep` selector next to Send
  (`[ai] mode`, default Normal). Each mode is a model and an effort per
  brain, set in Settings (`[ai.api_modes.quick]`,
  `[ai.claude_code_modes.deep]`, `[ai.codex_modes.normal]` ...): Quick
  Sonnet / medium for routine changes, Normal Opus / medium, Deep Opus /
  high for hard debugging (Codex: its default model with low / medium /
  high). The mode goes with each message, so switching keeps the
  conversation (the next request re-reads it once without the cache);
  the usage line shows the model that answered and the mode. A settings
  file from before the modes keeps its model and effort as the Normal mode.
* **Keeping a session's usage down**: every message has a step limit
  (`[ai] max_steps`, 60: API requests or CLI tool calls; at the limit the
  designer sums up and you type "continue"), Claude Code and Codex
  summarise the conversation once it nears `[ai] compact_at_tokens`
  (160 000; 0 = the CLI's own default), screenshots are 1x unless the AI
  asks for more, long files are read in parts with an outline, and several
  edits to a file go in one `patch_file` call. Higher effort means more
  hidden thinking kept in the conversation. See crates/ferrite-ai/README.md.

## Packaging

`tools/package/linux.sh`, `windows.sh` (cross-built from Linux) and
`macos.sh` (run on a Mac) write release packages to `dist/`; see
[tools/package/README.md](tools/package/README.md).

## ESP32-S3

`ports/esp32` runs the same core on a LilyGO T-Display-S3 AMOLED (Rust std
staticlib in an ESP-IDF 6.1 project; dual-core: emulation and display in
parallel). Verified in Espressif's QEMU, where a self-test matches the
desktop core bit for bit; not yet run on the board. See its README for
flashing (it backs up the existing app first).

## Web, Android and iOS

`ports/web` is Ferrite compiled to WebAssembly: an installable, offline
Progressive Web App with WebGL2 shaders, AudioWorklet sound, gamepads and a
touch keyboard and joystick, bit-identical to the native core. `./build.sh`
writes the site to `ports/web/dist/`; see [ports/web/README.md](ports/web/README.md).
It is only ever served locally unless you choose to host it.

## Glimmerwood

`games/showcase` is an original game written on the Ferrite Game Kit
(`games/kit`): a firefly relights the lanterns of eight night gardens, with
light drawn in attribute colours, five creature types, a hi-score table and
an attract-mode demo. In the emulator's frame-budget test, Glimmerwood runs
at the nominal 50 fps on the 48K (beeper) and 128K (AY music) with the
autopilot moving through each of its eight gardens and constant flaring.
The test checks the game's overrun counter. Glimmerwood builds to `games/showcase/build/glimmerwood.tap`
and a turbo `.tzx` through `zx-pack`. See [games/showcase/README.md](games/showcase/README.md)
and [games/kit/README.md](games/kit/README.md).
