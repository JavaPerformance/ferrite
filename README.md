# Ferrite Studio

**[Windows x64 ZIP](https://github.com/JavaPerformance/ferrite/releases/download/v1.0.0-rc.2/Ferrite-Windows-x86_64.zip)** · **[Mac – Apple silicon](https://github.com/JavaPerformance/ferrite/releases/download/v1.0.0-rc.2/Ferrite-macOS-arm64.zip)** · **[Mac – Intel](https://github.com/JavaPerformance/ferrite/releases/download/v1.0.0-rc.2/Ferrite-macOS-x86_64.zip)** · **[Linux x86-64](https://github.com/JavaPerformance/ferrite/releases/download/v1.0.0-rc.2/Ferrite-Linux-x86_64.tar.gz)**

Version 1.0.0-rc.2. Downloads become available when the release build passes and the candidate is published. [Build status](https://github.com/JavaPerformance/ferrite/actions/workflows/release.yml) · [System requirements](RELEASE-NOTES.md)

Write a ZX Spectrum game in Boriel ZX BASIC, C or Z80 assembly. Build it, play it and debug it in the same window.

- **A faster compiler for Boriel ZX BASIC.** Across 24 typed BASIC benchmarks on the emulated 48K, Ferrite’s generated Z80 code ran **3.67× as fast** as Boriel zxbc 1.19.0 at `-O2` (geometric mean). [Ferrite timings](crates/zxc/bench/baseline.txt) · [Boriel timings](crates/zxc/bench/scoreboard.txt)
- **A new C compiler for the Z80.** Write the game logic in C, call your assembly routines and step through the result in the source debugger. Cinder Convoy below is a playable example. [C compiler and tools](crates/zxc/README.md)
- **A Game Kit for all three languages.** Start with sprites, tile maps, input and sound already working, or open a complete game and change how it plays. [Game Kit](games/kit/README.md) · [Twenty editable games](games/anthology/README.md)

[![Ferrite’s project tree, Cinder Convoy running on the 48K, and its C source open side by side](docs/screenshots/cinder-convoy-studio.png)](docs/screenshots/cinder-convoy-studio.png)

*The rover takes a hit in the Ash Canal in [Cinder Convoy](games/cinder-convoy/README.md). Its C game logic is open on the right and its assembly routines are in the project tree on the left.*

## Quick start

1. Extract the **entire ZIP** on Windows and open **`ferrite.exe`**. On macOS, extract `Ferrite.app` and open it. On Linux, extract the archive and run `./ferrite`. Keep the tools and the `games` directory together.
2. Copy the package’s `games` directory somewhere writable (on a Mac, find it inside `Ferrite.app/Contents/Resources`). In Studio, choose **File → Open project…** and select `games/anthology/wick-and-wicker/ferrite-game.toml` in your copy. Choose **Build & Run**, then click the Spectrum display to steer. The [game’s controls and rules](games/anthology/wick-and-wicker/README.md) explain how to guide the moths home.
3. Open **Tools → Music Studio** or **Tools → Graphics Studio** to work on sound and artwork. **Back to Studio** returns to the project. **Help** contains searchable instructions. Each desktop package includes the illustrated 200-page `Ferrite-Studio-Manual.pdf` and the offline `Programmers-Guide.html`.

Choose another project from the [twenty-game collection](games/anthology/README.md), try the [Cinder Convoy bonus game](games/cinder-convoy/README.md), or build your own from the [programmer’s guide](docs/PROGRAMMERS-GUIDE.md).

## Inside the Studio

**Game Library.** Add a folder of tapes and snapshots to browse it by screenshot. This shelf includes Glimmerwood’s loading screen and a saved drive in Tideway.

[![Eight games in the Library grid, including Cogwhistle’s isometric room and Tideway’s road](docs/screenshots/game-library.png)](docs/screenshots/game-library.png)

**Graphics Studio.** Place a ladder, a platform or a hazard, then choose **Play from here** to try the jump. The Entrance Hall from [Rooms](games/rooms/README.md) is open in the tile editor and running beside it on the emulated 48K.

[![The Rooms tile editor and Spectrum preview show the same brick hall, ladder and platforms](docs/screenshots/graphics-rooms.png)](docs/screenshots/graphics-rooms.png)

**Music Studio.** Two seconds into the demo song, the three scopes show the 128K AY chip’s voices. The spectrum shows which frequencies are sounding at that instant, and the spectrogram traces them through the phrase.

[![A piano keyboard above the three AY waveforms, frequency spectrum and spectrogram in Music Studio](docs/screenshots/music-scopes.png)](docs/screenshots/music-scopes.png)

## Build from source

Run these commands from the repository root. The desktop application has its own Cargo workspace.

```sh
cargo build --release --locked --manifest-path crates/ferrite/Cargo.toml
crates/ferrite/target/release/ferrite
cargo test --release --locked
```

If you set `CARGO_TARGET_DIR`, the executable is in its `release` directory. The desktop uses Vulkan. The optional `llvm` feature adds the warp engine and native BASIC and requires LLVM 22. Packaging instructions cover the web player, resources and companion tools. [Build and package details](tools/package/README.md)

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

Ferrite emulates the Spectrum 16K, 48K, 128K, +2, +2A, +3, Pentagon 128 and Timex TC2048.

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

Open **Tools → AI game designer** with a game project loaded. The designer can inspect the selected machine, explain a routine, build a tape, exercise game input and take a screenshot. The Music Studio co-composer can also draft a phrase for audition. Review the route and the context preview before sending a request to a provider.

To connect an MCP client, launch the packaged `ferrite-mcp --project DIR --model 48k` over stdio. Start with `project_info`; the operator guide walks through loading the tape, running frames and checking the result. [Operator guide](docs/studio/AI-REFERENCE.md) · [Designer configuration and tools](crates/ferrite-ai/README.md)

## Packaging

GitHub Actions builds the Windows and Linux downloads with profile-guided optimization. Each archive includes the Studio, compiler, language server, MCP server, games and offline manuals. The packaging guide also covers local builds and the macOS recipe. [Release workflow](.github/workflows/release.yml) · [Packaging guide](tools/package/README.md)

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
