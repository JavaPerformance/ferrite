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

Every package carries:

* `ROMS-COPYRIGHT.txt`: Amstrad's permission to distribute the built-in ROMs
  (`roms/README.copyright`). Third-party firmware (esxDOS, TR-DOS, the
  Interface 1 ROM) is never bundled; users point Ferrite at their own copies.
* `THIRD-PARTY-LICENSES.txt`: every Rust dependency with its licence, from
  `cargo tree`.
* The README.

The icon (`assets/`) is an original design: a dot-matrix "F" shaded through
the Spectrum's bright palette. It deliberately avoids Sinclair's rainbow-flash
trade dress. `assets/ferrite.desktop` is the Linux desktop entry.

## Platform notes

* **Linux:** the tarball is self-contained; `share/` follows the XDG layout
  so it can be copied into `~/.local` or `/usr/local`. Vulkan, ALSA/PulseAudio
  and X11/Wayland libraries come from the system.
* **Windows:** cross-built and packaged here, but not yet run on Windows (no
  Wine on the build host). Vulkan comes with the GPU driver. The build is MinGW, so no
  Visual C++ runtime is needed.
* **macOS:** untested so far. The script bundles `libMoltenVK.dylib` into the
  app and points the Vulkan loader at it; the app is signed ad hoc, so the
  first launch needs right-click > Open (or notarisation with a developer ID).

Packaged binaries are stripped (8 MB for Linux, 7 MB zipped for Windows); the
build in `target/package` keeps line tables so crash backtraces from it stay
readable. Dependency licences are all permissive (MIT, Apache-2.0, BSD, ISC,
Zlib, Unicode) except `option-ext` (MPL-2.0, file-level copyleft: satisfied
because its source is unmodified and available on crates.io).

`macos-check.sh` runs `cargo check` for `aarch64-apple-darwin` from Linux
(clang plus two stand-in SDK headers for ring's C code): it catches
macOS-only compile errors without a Mac, but links nothing.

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
