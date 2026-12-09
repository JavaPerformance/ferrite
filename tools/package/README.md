# Packaging Ferrite

Each script writes a complete desktop archive into `dist/`. Set `FERRITE_DIST` to an absolute path for a particular candidate. An existing archive retains its contents if a build is repeated.

| Script | Output | Runs on | Needs |
|---|---|---|---|
| `linux.sh` | `ferrite-VERSION-linux-ARCH.tar.gz`, plus `Ferrite-VERSION-ARCH.AppImage` when `appimagetool` is on the PATH | Linux | Rust (Vulkan is loaded at run time) |
| `windows.sh` | `ferrite-VERSION-windows-x86_64.zip` | Linux (cross-compiled) | rustup `stable` with `x86_64-pc-windows-gnu`, `x86_64-w64-mingw32-gcc` |
| `macos.sh` | `Ferrite-VERSION-macos-ARCH.zip` (Ferrite.app) | macOS only | Xcode command-line tools, the LunarG Vulkan SDK (MoltenVK) |

Extra arguments go to `cargo build`, e.g. `tools/package/linux.sh --features llvm`
for the LLVM recompiler and native BASIC (needs LLVM 22 at build time; the
binary links it statically).

For the optimized Linux build, set `FERRITE_LINUX_STUDIO` to the absolute path of a Studio already built from the same checkout to package the measured PGO build. The script builds the companion tools and installs the supplied Studio binary.

Every package carries:

* `ROMS-COPYRIGHT.txt`: Amstrad's permission to distribute the built-in ROMs
  (`roms/README.copyright`). Third-party firmware (esxDOS, TR-DOS, the
  Interface 1 ROM) is never bundled; users point Ferrite at their own copies.
* `THIRD-PARTY-LICENSES.txt`: every Rust dependency with its licence, from
  `cargo tree`. `THIRD-PARTY-NOTICES.txt` carries the notice, copyright and licence files supplied in their crate archives, including embedded font licences. Some archives supply their licence identifier alone.
* The desktop executable, `zxc`, `zx-lang-server`, and `ferrite-mcp`.
* The Game Kit, a local copy of the web player, and the offline
  `Programmers-Guide.html` and `Ferrite-Studio-Manual.pdf`. Build the web player with `ports/web/build.sh`
  before packaging. The release build machine needs Python 3 and Pandoc
  to assemble the guide. Readers only need a browser.
* All twenty games, their editable sources, the shared language and Kit modules, and a built tape for each game and the alternative BASIC edition of The Bell Below. The installer builds the tapes from the staged sources with a host-native `zxc`. Set `FERRITE_HOST_ZXC` to a host compiler built from this checkout to reuse it during a cross-build.
* Editable Cinder Convoy and Glimmerwood projects. The packaging script rebuilds Glimmerwood and compares both TAP and TZX byte-for-byte with the canonical tapes as well as the web demo.
* The package README and release notes.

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

## Build and check a Linux candidate

The Linux x86-64-v2 Studio build uses fat LTO, one codegen unit, unwind support and a local LLVM instrumentation profile. Less frequently executed dependencies are optimized for size. From the repository root:

```sh
# Train once per toolchain and workload. LLVM_PROFDATA must match rustc -vV.
LLVM_PROFDATA=llvm-profdata tools/package/linux-pgo.sh --train target/release-training
tools/package/linux-pgo.sh target/release-training/merged.profdata

# Build the offline web resources in a new directory.
FERRITE_WEB_DIST="$PWD/target/release-web" ports/web/build.sh

# Assemble the tarball and verify the extracted tools and every tape.
export FERRITE_WEB_PORT="$PWD/target/release-web"
export FERRITE_LINUX_STUDIO="$PWD/target/agent-fast/x86_64-unknown-linux-gnu/release/ferrite"
export FERRITE_DIST="$PWD/dist/1.0.0-rc.1"
tools/package/linux.sh
python3 tools/package/check-desktop.py "$FERRITE_DIST"/ferrite-*-linux-x86_64.tar.gz target/package-evidence
```

Use the desktop compiler's matching `llvm-profdata` and a working Vulkan driver for the headless UI training. Each training run uses a fresh directory and private config. An existing profile can be passed directly to `linux-pgo.sh`. On this host the compiler is built with LLVM 23. This build requires glibc 2.43.

On a Linux cross-build host, `tools/package/windows.sh` writes a Windows ZIP. Run `python3 tools/package/check-desktop.py "$FERRITE_DIST"/ferrite-*-windows-x86_64.zip target/package-evidence` to check its archive, resources, MinGW imports and tape data. Run the included PowerShell check on Windows for native acceptance.

### Print manual

The package includes the English A4 `Ferrite-Studio-Manual.pdf` beside the HTML guide. To regenerate it locally, run `python3 tools/package/manual.py dist/docs/Ferrite-Studio-Manual.pdf` at the repository root. The generator uses Python 3, Pycairo, PyGObject with Pango/PangoCairo, Pillow, Pandoc and the DejaVu and Old Standard TT font families. Use `pdfinfo` for the page count and `qpdf --check` for syntax. A packager can set `FERRITE_STUDIO_MANUAL` to that file to use the same proofed PDF on Linux, macOS and Windows. The workshops are authored in `docs/manual/workshops.md`; the reference comes from the project guides and the Kit calling contracts.

Run `python3 tools/package/guide.py dist/docs` to build the offline HTML Programmer's Guide. The standalone game collection builds with `python3 tools/package/games.py dist/Ferrite-Spectrum-Games.zip target/package/release/zxc`. Place these three files alongside the desktop releases to have `check-desktop.py` verify matching manuals and all 22 collection tapes.
