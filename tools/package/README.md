# Packaging Ferrite

Release packages are written to `dist/` at the workspace root. Nothing here
uploads anything: publishing a release is a separate, manual step.

| Script | Output | Runs on | Needs |
|---|---|---|---|
| `linux.sh` | `ferrite-VERSION-linux-ARCH.tar.gz`, plus `Ferrite-VERSION-ARCH.AppImage` when `appimagetool` is on the PATH | Linux | Rust (Vulkan is loaded at run time) |
| `windows.sh` | `ferrite-VERSION-windows-x86_64.zip` | Linux (cross-compiled) | rustup `stable` with `x86_64-pc-windows-gnu`, `x86_64-w64-mingw32-gcc` |
| `macos.sh` | `Ferrite-VERSION-macos-ARCH.zip` (Ferrite.app) | macOS only | Xcode command-line tools, the LunarG Vulkan SDK (MoltenVK) |

Extra arguments go to `cargo build`, e.g. `tools/package/linux.sh --features llvm`
for the LLVM recompiler and native BASIC (needs LLVM 22 at build time; the
binary links it statically).

On Linux, set `FERRITE_LINUX_STUDIO` to the absolute path of a Studio already built from the same checkout to package the measured PGO build. The script builds the companion tools and installs the supplied Studio binary.

Every package carries:

* `ROMS-COPYRIGHT.txt`: Amstrad's permission to distribute the built-in ROMs
  (`roms/README.copyright`). Third-party firmware (esxDOS, TR-DOS, the
  Interface 1 ROM) is never bundled; users point Ferrite at their own copies.
* `THIRD-PARTY-LICENSES.txt`: every Rust dependency with its licence, from
  `cargo tree`.
* The desktop executable, `zxc`, `zx-lang-server`, and `ferrite-mcp`.
* The Game Kit, a local copy of the web player, and the offline
  `Programmers-Guide.html` and `Ferrite-Studio-Manual.pdf`. Build the web player with `ports/web/build.sh`
  before packaging. The release build machine needs Python 3 and Pandoc
  to assemble the guide. Readers only need a browser.
* All twenty games, their editable sources, the shared language and Kit modules, and a built tape for each game and the alternative BASIC edition of The Bell Below. The installer builds the tapes from the staged sources with a host-native `zxc`. Set `FERRITE_HOST_ZXC` to a host compiler built from this checkout to reuse it during a cross-build.
* The README.

The icon (`assets/`) is an original design: a dot-matrix "F" shaded through
the Spectrum's bright palette. It deliberately avoids Sinclair's rainbow-flash
trade dress. `assets/ferrite.desktop` is the Linux desktop entry.

## Platform notes

* **Linux:** the tarball includes the application and game resources; `share/` follows the XDG layout
  so it can be copied into `~/.local` or `/usr/local`. Vulkan, ALSA/PulseAudio
  and X11/Wayland libraries come from the system. The 9 December x86-64 PGO candidate imports GLIBC_2.43 on its Gentoo build host. Older glibc distributions need a build against their baseline.
* **Windows:** cross-built and packaged here, but not yet run on Windows (no
  Wine on the build host). From the extracted ZIP, run `.\windows-smoke.ps1 -Desktop` in PowerShell to build the three examples, render the 48K demo, and exercise window creation and resizing. The check prints the path to its screenshots and logs. Vulkan comes with the GPU driver. The build is MinGW, so no
  Visual C++ runtime is needed.
* **macOS:** untested so far. The script bundles `libMoltenVK.dylib` into the
  app and points the Vulkan loader at it; the app is signed ad hoc, so the
  first launch needs right-click > Open (or notarisation with a developer ID).

Packaged binaries are stripped; the
build in `target/package` keeps line tables so crash backtraces from it stay
readable. The package licence inventory records the dependency versions and licence identifiers for the selected platform.

`macos-check.sh` type-checks the Apple Silicon desktop target with the installed
macOS SDK. On a Mac it asks `xcrun` for the SDK. From Linux, set `SDKROOT`
to a genuine SDK. Linking, signature verification, and opening the app
bundle are separate steps in native macOS qualification.

## Queued: release build flags (user, 2026-12-07)

To do when the builders are quiet; packaging scripts only, development
builds stay as they are (fast rebuilds):

1. Full LTO with one codegen unit for the app in packaged builds (today
   `crates/ferrite` uses thin LTO, 4 units; the emulator workspace already
   uses fat LTO, 1 unit). `-O3` needs nothing: release is opt-level 3.
2. `-C target-cpu=x86-64-v2` for the x86-64 Linux and Windows packages (every
   x86-64 PC since about 2009; not v3, which excludes low-end CPUs sold
   until about 2020).
3. Measure each against today's package build: headless `emu_ms_avg`
   (Glimmerwood, Vector 128K, bench.tap), warp speed, the zxc fuzz/bench
   wall time, binary size. Keep only what measures as a win.
4. Optional, at release time: profile-guided optimisation (PGO) of the Z80
   core and machine, trained on headless runs of the games and the test
   suites; expected to beat 1-2 for warp and headless work.

**Done locally, 2026-12-09 (the user's fast build).**
* **The build:** `x86-64-v2`, fat LTO, 1 codegen unit and PGO, stripped, with no debug info. The crates that are never hot are at `opt-level = "s"`. It is 40.7 MB, at `target/agent-fast/x86_64-unknown-linux-gnu/release/ferrite`.
* **The scripts:** `tmp/pgo/pgo.sh` makes the instrumented build, the headless training (playtests of Tideway, Saltglass and Glimmerwood; UI renders with 3 filters; unit tests), the merge with `/usr/lib/llvm/23/bin/llvm-profdata` (rustc 1.99's LLVM 23) and the final build. `tmp/pgo/size.sh` makes the size build, with the list of cold crates. The profile is `tmp/pgo/merged.profdata`.
* **Measured on robot play of Glimmerwood:** 1.27x faster than the plain release build. The size steps cost no speed.
* **Sizes:** stripped alone is 45.3 MB, with the cold crates at `s` 40.7 MB, and adding `panic = "abort"` 35.9 MB. **The user chose not to use abort** ("the less dangerous" build): the pixel editor, the AI tools, the LSP worker and zx-sweep rely on `catch_unwind`.
* **Not trained:** Glimmerwood 2, which needs its generated `gen/` tables.


### Print manual

The package includes the English A4 `Ferrite-Studio-Manual.pdf` beside the HTML guide. To regenerate it locally, run `python3 tools/package/manual.py tmp/creator-release/Ferrite-Studio-Manual.pdf` at the repository root. The generator uses Python 3, Pycairo, PyGObject with Pango/PangoCairo, Pillow, Pandoc and the DejaVu and Old Standard TT font families. Use `pdfinfo` for the page count and `qpdf --check` for syntax. A packager can set `FERRITE_STUDIO_MANUAL` to that file to use the same proofed PDF on Linux, macOS and Windows. The workshops are authored in `docs/manual/workshops.md`; the reference comes from the project guides and the Kit calling contracts.
