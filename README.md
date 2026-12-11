# Ferrite Studio

**Download Ferrite Studio RC3 preview**

**[Windows x64 (ZIP)](https://github.com/JavaPerformance/ferrite-releases/releases/download/rc3-preview/Ferrite-Windows-x86_64.zip)** · **[Linux x86-64 (tar.gz)](https://github.com/JavaPerformance/ferrite-releases/releases/download/rc3-preview/Ferrite-Linux-x86_64.tar.gz)** · **[Mac Apple silicon (ZIP)](https://github.com/JavaPerformance/ferrite-releases/releases/download/rc3-preview/Ferrite-macOS-arm64.zip)** · **[Mac Intel (ZIP)](https://github.com/JavaPerformance/ferrite-releases/releases/download/rc3-preview/Ferrite-macOS-x86_64.zip)**

On Windows, extract the entire ZIP and open `ferrite.exe`. Studio requires a Vulkan-capable graphics driver. The Windows package and compiler checks passed. The test runner could not load a Vulkan driver to verify rendering. [Windows test log](https://github.com/JavaPerformance/ferrite/actions/runs/48647258845/job/149632456324)

[Checksums](https://github.com/JavaPerformance/ferrite-releases/releases/download/rc3-preview/SHA256SUMS) · [All releases](https://github.com/JavaPerformance/ferrite-releases/releases) · [System requirements](#system-requirements) · [Build from source](#build-from-source)

Boot a ZX Spectrum, write a game in BASIC, C or Z80 assembly, and step through it in the debugger. **Ferrite BASIC is our independent Rust implementation of the Boriel ZX BASIC dialect.** José Manuel Rodríguez de la Rosa (“Boriel”) created the language and developed the upstream compiler with the Boriel BASIC contributors. Ferrite also includes a C compiler for the Z80 and a Game Kit for all three languages. Across 24 typed BASIC benchmarks on the emulated 48K, Ferrite BASIC’s generated code ran **3.67× as fast as Boriel zxbc** (geometric mean, zxbc 1.19.0 at `-O2`). [Ferrite timings](crates/zxc/bench/baseline.txt) · [Boriel timings](crates/zxc/bench/scoreboard.txt)

[![Ferrite Studio showing the game Library, a ZX Spectrum 48K at startup and the AI Designer](docs/screenshots/emulator-library.png)](docs/screenshots/emulator-library.png)

*The 48K startup screen with the CRT filter, the game Library on the left and the AI Designer on the right.*

- **Ferrite BASIC.** Compile typed BASIC to Z80 machine code and load its tape on the Spectrum. The compiler, runtime and BASIC include files ship with Ferrite. [BASIC user guide](docs/programming/basic-user.md) · [Boriel attribution and licences](licenses/boriel/README.md)
- **A new C compiler for the Z80.** Write the game logic in C, call your assembly routines and step through the result in the source debugger. [C compiler and tools](crates/zxc/README.md)
- **A Game Kit for all three languages.** Start with sprites, tile maps, input and sound already working, or open a complete game and change how it plays. [Game Kit](games/kit/README.md) · [Twenty editable games](games/anthology/README.md)

On Linux, extract the download and run `./install.sh` inside the extracted folder. It installs the whole Studio for your user and adds **Ferrite Studio** to the applications menu. You can then delete the extracted download. If you run a portable or development copy, choose **File → Install desktop launcher** to register that copy in place.

## System requirements

The desktop Studio renders through Vulkan. The release packages include the emulator, assembler, Ferrite C and BASIC compilers, Game Kit and LLVM accelerators. To play a game or build one in Studio, extract the package for your machine. Rust, LLVM and the Vulkan SDK are development tools and can be left off a player's machine.

| Download | What you need to run it |
| --- | --- |
| Windows x64 | Windows 10 or later (64-bit) on an Intel or AMD CPU supporting x86-64-v2. Install your GPU manufacturer's Vulkan-capable graphics driver. It supplies the Vulkan loader (`vulkan-1.dll`). The release links the Microsoft C runtime statically. [Windows target baseline](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html) |
| macOS, Apple silicon or Intel | Choose Apple silicon for M-series Macs or Intel for an x86-64-v2 Mac. The app targets macOS 11 or later and needs Metal-capable graphics. Both ZIPs include MoltenVK, which runs Vulkan on Metal. The candidate is ad hoc signed. |
| Linux x86-64 | An x86-64-v2 CPU, a glibc-based desktop with X11 or Wayland, and a Vulkan loader (`libvulkan.so.1`) plus a driver for your GPU. Ferrite also uses ALSA, libudev, D-Bus and libxkbcommon. The release workflow builds on Ubuntu 24.04. Older distributions can build from source against their own glibc. |

If Studio reports a Vulkan error, list the devices its loader can see. From the extracted folder, run `.\ferrite.exe --list-gpus` in Windows PowerShell, `./ferrite --list-gpus` on Linux or `./Ferrite.app/Contents/MacOS/ferrite --list-gpus` on macOS. The command-line game compiler (`zxc`) can build tapes without a graphics device. [Platform checks and known limits](RELEASE-NOTES.md#compatibility-in-this-candidate)

## Quick start

1. Extract the **entire ZIP** on Windows and open **`ferrite.exe`**. On macOS, extract `Ferrite.app` and open it. On Linux, extract the archive and run `./ferrite`. Keep the tools and the `games` directory together.
2. Copy the package’s `games` directory somewhere writable (on a Mac, find it inside `Ferrite.app/Contents/Resources`). In Studio, choose **File → Open project…** and select `games/anthology/wick-and-wicker/ferrite-game.toml` in your copy. Choose **Build & Run**, then click the Spectrum display to steer. The [game’s controls and rules](games/anthology/wick-and-wicker/README.md) explain how to guide the moths home.
3. Open individual tabs from **Tools → Music** or **Tools → Graphics**. Drag their headers between docks, or right-click a header to choose its dock. Ferrite remembers the arrangement. **Help** contains searchable instructions. Each desktop package includes the illustrated 200-page `Ferrite-Studio-Manual.pdf` and the offline `Programmers-Guide.html`.

To put artwork or music in your game, choose **Use in game…** in Tracker or Asset editor, then **Build & Run**. [Project assets and game labels](docs/studio/PROJECT-ASSETS.md)

For a small first edit, redraw a harbour light or program a drum loop in the [two 48K demos](games/examples/README.md). The [games and demos index](games/README.md) also points to complete projects, from platform physics in Rooms to the same game written in assembly and C.

## Programming guides

| Subject | Learn by doing | Look up a detail |
| --- | --- | --- |
| Ferrite C | [Move a harbour light with O and P](docs/programming/c-user.md) | [Types, runtime, compiler options and assembly calls](docs/programming/c-reference.md) |
| Ferrite BASIC | [Build a tide gauge and count safe crossings](docs/programming/basic-user.md) | [Language, Spectrum commands and Boriel compatibility](docs/programming/basic-reference.md) |
| Game Kit | [Steer a ship to a beacon on the 48K and 128K](docs/programming/kit-user.md) | [Modules, frame sequence, sprites and calling contracts](docs/programming/kit-reference.md) |

The same six guides are in **Help → Documentation**. Desktop packages include three printable books in the `Programming-Guides` folder.

## Inside the Studio

**A Mandelbrot viewer for the 48K.** In this session, Ferrite’s AI Designer wrote the viewer in C in under 90 seconds. It then built the tape and ran it on the emulated ZX Spectrum 48K. Press **1** for the full set, **2** for Seahorse Valley or **3** for Elephant Valley.

[![The AI Designer’s test runs on the left, the colour Mandelbrot set on the 48K display in the centre, and the C source on the right](docs/screenshots/AI-Mandelbrot.png)](docs/screenshots/AI-Mandelbrot.png)

**Code and play.** The rover takes a hit in the Ash Canal in Cinder Convoy. Its C game logic is open on the right and its assembly routines are in the project tree on the left. [Cinder Convoy](games/cinder-convoy/README.md)

[![Ferrite’s project tree, Cinder Convoy running on the 48K, and its C source open side by side](docs/screenshots/cinder-convoy-studio.png)](docs/screenshots/cinder-convoy-studio.png)

**Game Library.** Add a folder of tapes and snapshots to browse it by screenshot. This shelf includes Glimmerwood’s loading screen and a saved drive in Tideway.

[![Eight games in the Library grid, including Cogwhistle’s isometric room and Tideway’s road](docs/screenshots/game-library.png)](docs/screenshots/game-library.png)

**Graphics Studio.** Place a ladder, a platform or a hazard, then choose **Play from here** to try the jump. The Entrance Hall from [Rooms](games/rooms/README.md) is open in the tile editor and running beside it on the emulated 48K.

[![The Rooms tile editor and Spectrum preview show the same brick hall, ladder and platforms](docs/screenshots/graphics-rooms.png)](docs/screenshots/graphics-rooms.png)

**Music Studio.** Two seconds into the demo song, the three scopes show the 128K AY chip’s voices. The spectrum shows which frequencies are sounding at that instant, and the spectrogram traces them through the phrase.

[![A piano keyboard above the three AY waveforms, frequency spectrum and spectrogram in Music Studio](docs/screenshots/music-scopes.png)](docs/screenshots/music-scopes.png)

## Build from source

Start in the repository root with Rust and Cargo installed. The release workflow pins Rust **1.99.1**. Choose the native toolchain for your machine. [Install Rust with rustup](https://rustup.rs/)

| Build host | Install before building Studio |
| --- | --- |
| Windows x64 | Install Visual Studio Build Tools with **Desktop development with C++**, including the Windows SDK. Use the `x86_64-pc-windows-msvc` Rust toolchain. [Microsoft setup guide](https://learn.microsoft.com/en-us/cpp/build/vscpp-step-0-installation?view=msvc-170) |
| macOS | Install the Xcode Command Line Tools with `xcode-select --install`. To run the unbundled executable, install MoltenVK, for example with `brew install molten-vk`. [MoltenVK for Homebrew](https://formulae.brew.sh/formula/molten-vk) |
| Ubuntu 24.04 | Install the native toolchain and headers with `sudo apt install build-essential pkg-config libasound2-dev libudev-dev libdbus-1-dev libwayland-dev libxkbcommon-dev`. For display, install `libvulkan1` and a driver such as `mesa-vulkan-drivers` for supported Intel/AMD graphics. |

Build Studio and the standalone Spectrum compiler from their respective Cargo workspaces. The same commands work in PowerShell and a Unix shell.

```sh
cargo build --release --locked --manifest-path crates/ferrite/Cargo.toml --bin ferrite
cargo build --release --locked -p zxc --bin zxc
```

| From the repository root | Windows PowerShell | Linux or macOS |
| --- | --- | --- |
| Start Studio | `.\crates\ferrite\target\release\ferrite.exe` | `./crates/ferrite/target/release/ferrite` |
| Build the BASIC Game Kit demo | `.\target\release\zxc.exe build games/kit/demo-bas` | `./target/release/zxc build games/kit/demo-bas` |

The game's tape is in `games/kit/demo-bas/build/`. If you set `CARGO_TARGET_DIR`, look for both executables in its `release` directory. The standard source build includes the Library and AI Designer. Precompiled shaders ship in the checkout. Install `glslc` when editing the shaders.

To run the default core and compiler tests, use `cargo test --release --locked` from the repository root. For Studio's tests, use `cargo test --release --locked --manifest-path crates/ferrite/Cargo.toml`. For a developer build with Warp and native Sinclair BASIC, install LLVM 22.1, set `LLVM_SYS_221_PREFIX` to its installation prefix and add `--features llvm` to the Studio build command. The packaged releases embed LLVM. [Desktop build details](crates/ferrite/README.md#building) · [Release packaging and PGO](tools/package/README.md)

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
| `crates/zxc`, `crates/zxc-*` | The Ferrite compilers: C (`zxc-c`) and Ferrite BASIC (`zxc-basic`, implementing the Boriel dialect) through one IR and Z80 backend, with `;@` routine contracts, `.fdbg` debug info, the runtime and the Game Kit bindings (`kit.h`, `kit.bas`); `zxc` builds projects mixing C, BASIC and asm (docs/compilers). |
| `crates/zx-library` | Game library: ZXDB through the ZXInfo API; downloads only titles whose distribution is permitted. |
| `crates/zx-unit` | Z80 unit tests for game projects (`tests/*.toml`): call a routine with given registers and memory, check registers, flags, memory, screen and T-states. |
| `crates/ferrite-ai` | AI game designer: the tool registry, the `ferrite-mcp` MCP server, the local Ollama, LM Studio and llama.cpp connections, hosted model APIs, and the Claude Code, Codex and Gemini CLI backends. [Choose a Designer model](docs/studio/AI-REFERENCE.md#choose-a-designer-model). |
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

The GitHub Actions release workflow builds Windows x64, Linux x86-64, and Apple silicon and Intel Mac downloads on native runners with optimization level 3 (`-O3`), fat LTO, profile-guided optimization and stripped symbols. Each archive includes the Studio, compiler, language server, MCP server, games and offline manuals. The packaging guide also covers local builds and the macOS recipe. [Release workflow](.github/workflows/release.yml) · [Packaging guide](tools/package/README.md)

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

## Licence

Copyright © 2026 Paul Anderson. The MIT licence covers Ferrite’s original software, documentation and example games. You can adapt and sell them. Keep the copyright and permission notice with copies or substantial portions. [MIT licence](LICENSE)

Ferrite BASIC implements the Boriel ZX BASIC dialect independently. The optional, separately installed `zxbc` compiler and its libraries retain their upstream licences. Desktop builds link LLVM under Apache 2.0 with LLVM Exceptions and include `LLVM-NOTICES.txt`. The bundled Spectrum ROMs also carry separate terms. [Boriel attribution and licences](licenses/boriel/README.md) · [LLVM licence](https://llvm.org/LICENSE.txt) · [ROM terms](roms/README.copyright)
