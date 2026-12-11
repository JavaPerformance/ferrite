# Packaging Ferrite

## Build a desktop release with GitHub Actions

The **Build Ferrite release** workflow builds on native Windows x64, Ubuntu 24.04 x86-64, Apple silicon and Intel Mac runners. All four builds use Rust 1.99.1 and its matching LLVM tools. Studio, `zxc`, the language server and the MCP server are instrumented, exercised on Spectrum workloads, then rebuilt at optimization level 3 (`-O3`) with the merged profile, fat LTO, one codegen unit and stripped symbols. The x86 builds target x86-64-v2 and the Apple silicon build targets M1. Windows links the MSVC runtime statically. [Workflow](../../.github/workflows/release.yml) · [Training workloads](native-pgo.py)

Before dispatching a release, build the Linux candidate locally using the commands below, run `tools/verify-all.sh`, and record the full commit from `git rev-parse HEAD` after both pass in a clean checkout. Enter that SHA in **Full commit SHA that passed the local release build and tests**. The workflow checks it against the selected ref before starting any native runner. Both Mac jobs wait for the Linux archive check and the Windows packaged application smoke test. The 10,000-program fuzz campaign, emulator and game regression suites, and full Studio tests run on the workstation. GitHub runners build and train the release binaries and check the extracted packages.

Mac runners cache the compiled LLVM SDK separately for Apple silicon and Intel. Each cache key includes the SDK recipe, runner image, deployment target, Xcode, Apple SDK and compiler versions. A cache hit still checks the SDK and rebuilds, trains and tests Ferrite. Training uploads each Mac architecture’s four native executables in a tar file with their build record. Packaging and native checks run in a separate job using that file. If packaging fails transiently on the same commit, use **Re-run failed jobs** in the original run while its intermediate artifacts are available (three days). This reuses trained binaries. The verified platform packages remain downloadable for 14 days.

Run **Actions → Build Ferrite release → Run workflow** on the development branch to get a test build. Leave **Publish** off. Download the combined release artifact from the successful run. It contains the ready-to-extract Windows ZIP, the two Mac app ZIPs, the Linux tarball, the standalone manuals and games, `BUILD-INFO.json` and `SHA256SUMS`. The build record identifies the source commit, toolchain, profile and four executable hashes for each platform.

Release builds start manually. To publish, push the matching `v<VERSION>` tag, then run `gh workflow run release.yml --ref "v$VERSION" -f locally_verified_commit="$VERIFIED_SHA" -f publish=true` with `VERSION` set to the desktop and web version and `VERIFIED_SHA` set to the commit that passed locally. The explicit dispatch builds each platform, tests the packages and publishes the verified assets to GitHub Releases. RC versions publish as prereleases. To resume an interrupted publish, rerun the failed jobs from the original Actions run. The README uses tag-specific asset URLs so it can link to a prerelease. A release in a private repository is available to its readers. [GitHub release links](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)

For public downloads with private source, use a separate public distribution repository. Create the matching version tag on that repository’s own release-index commit. In the source repository, set the Actions variable `FERRITE_RELEASE_REPOSITORY` to its `owner/name` and the Actions secret `FERRITE_RELEASE_TOKEN` to a fine-grained token with **Contents: read and write** on that destination. Keep the public releases page linked in the main README. While a candidate is building, link only to available packages and label private Actions downloads. After publication, check each public asset URL without credentials and replace the temporary links with direct downloads. Only the final publish step uses that token. The public assets include the build record, packaged tools, example game sources and manuals. The application source stays in the original repository.

To publish the exact packages from a successful manual build, use the GitHub CLI login that can read the source run and write releases in the downloads repository. From the build's source checkout, set `VERSION` and `GITHUB_RUN_ID` to the chosen version and run number. The public downloads repository needs its matching tag. These commands reuse the checked artifacts and consume no additional runner time.

```sh
export GITHUB_REPOSITORY=JavaPerformance/ferrite
export FERRITE_RELEASE_REPOSITORY=JavaPerformance/ferrite-releases
export GITHUB_RUN_ID
assets=$(mktemp -d)
source_sha=$(gh run view "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY" --json headSha --jq .headSha)
gh run download "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY" --name "Ferrite-$VERSION-release" --dir "$assets"
tools/package/publish-release.sh "v$VERSION" "$source_sha" "$assets"
```

The main downloads are `Ferrite-Windows-x86_64.zip`, `Ferrite-macOS-arm64.zip`, `Ferrite-macOS-x86_64.zip` and `Ferrite-Linux-x86_64.tar.gz`. Extract the whole archive. Windows users open `ferrite.exe`, Mac users open `Ferrite.app`, and Linux users run `./ferrite`. The packaged compiler builds the included games without installing Rust.

## Local packaging

To reproduce the hosted Linux build, run the following from the checkout on a machine with the workflow's build dependencies, a working Vulkan driver and the pinned `wasm-bindgen` CLI. Use new output directories for each build.

```sh
export RUSTUP_TOOLCHAIN=1.99.1 FERRITE_RUST_TOOLCHAIN=1.99.1
rustup toolchain install 1.99.1 --profile minimal --component llvm-tools-preview --target wasm32-unknown-unknown
python3 tools/package/native-pgo.py --build-llvm --train-ui --output target/native-linux
tools/package/ci-release.sh resources target/release-resources
tools/package/ci-release.sh package linux target/release-resources target/native-linux dist/native-linux
```

For native Windows, use an **x64 Native Tools Command Prompt for Visual Studio** with the Windows SDK and Python 3.11 or newer. Run the following in the checkout. GitHub Actions packages the resulting executables and tests the extracted ZIP on Windows. The same packaging helper accepts `windows` and the Windows output directory on a Linux staging host.

```bat
set RUSTUP_TOOLCHAIN=1.99.1
rustup toolchain install 1.99.1 --profile minimal --component llvm-tools-preview
python tools\package\native-pgo.py --build-llvm --output target\native-windows
```

Each script writes a complete desktop archive into `dist/`. Set `FERRITE_DIST` to an absolute path for a particular candidate. An existing archive retains its contents if a build is repeated.

| Script | Output | Runs on | Needs |
|---|---|---|---|
| `linux.sh` | `ferrite-VERSION-linux-ARCH.tar.gz`, plus `Ferrite-VERSION-ARCH.AppImage` when `appimagetool` is on the PATH | Linux | Rust (Vulkan is loaded at run time) |
| `windows.sh` | `ferrite-VERSION-windows-x86_64.zip` | Linux (cross-compiled) | rustup `stable` with `x86_64-pc-windows-gnu`, `x86_64-w64-mingw32-gcc` |
| `macos.sh` | `Ferrite-VERSION-macos-ARCH.zip` (Ferrite.app) | macOS only | Xcode command-line tools, the LunarG Vulkan SDK (MoltenVK) |

Release builds statically link LLVM 22.1.8 into the Studio. The SDK build needs CMake, Ninja and a native C++ compiler. `--build-llvm` downloads the pinned LLVM source, verifies its SHA-512 and builds the host backend. Set `FERRITE_LLVM_ARCHIVE` to an existing copy of `llvm-project-22.1.8.src.tar.xz` for an offline build. Rust’s matching `llvm-profdata` merges the training counters on the build machine.

To reuse the SDK or run a local packaging script, prepare it once and point Cargo at it.

```sh
export LLVM_SYS_221_PREFIX="$PWD/target/llvm-22.1.8"
python3 tools/package/llvm_sdk.py "$LLVM_SYS_221_PREFIX"
```

The MinGW cross-build needs Windows-targeted static archives and a host-runnable `llvm-config`. The hosted Windows release builds natively with MSVC. The package checks inspect the Studio’s library imports and run `ferrite --test-llvm` from the extracted package. That command executes both a compiled Z80 loop and a native Sinclair BASIC program.

For the optimized Linux build, set `FERRITE_LINUX_STUDIO` to the absolute path of a Studio already built from the same checkout to package the measured PGO build. The script builds the companion tools and installs the supplied Studio binary.

Every package carries:

* `ROMS-COPYRIGHT.txt`: Amstrad's permission to distribute the built-in ROMs
  (`roms/README.copyright`). Third-party firmware (esxDOS, TR-DOS, the
  Interface 1 ROM) is never bundled; users point Ferrite at their own copies.
* `THIRD-PARTY-LICENSES.txt`: every Rust dependency with its licence, from
  `cargo tree`. `THIRD-PARTY-NOTICES.txt` carries the notice, copyright and licence files supplied in their crate archives, including embedded font licences. Some archives supply their licence identifier alone.
* `licenses/boriel/README.md` credits the Boriel ZX BASIC language and explains which compiler and libraries Ferrite ships. `AGPL-3.0.txt` in that directory reproduces the licence supplied with the external zxbc 1.19.0 reference compiler.
* `LLVM-NOTICES.txt` contains the upstream licence and notices collected from the pinned LLVM source.
* The desktop executable, `zxc`, `zx-lang-server`, and `ferrite-mcp`.
* The Game Kit, a local copy of the web player, and the offline
  `Programmers-Guide.html` and `Ferrite-Studio-Manual.pdf`. Build the web player with `ports/web/build.sh`
  before packaging. The release build machine needs Python 3 and Pandoc
  to assemble the guide. Readers only need a browser.
* All twenty games, their editable sources, the shared language and Kit modules, and a built tape for each game and the alternative BASIC edition of The Bell Below. The installer builds the tapes from the staged sources with a host-native `zxc`. Set `FERRITE_HOST_ZXC` to a host compiler built from this checkout to reuse it during a cross-build.
* Editable Cinder Convoy and Glimmerwood projects. The packaging script rebuilds Glimmerwood and compares both TAP and TZX byte-for-byte with the canonical tapes as well as the web demo.
* The package README and release notes.

The Ferrite icon combines an ivory F with four diagonal Spectrum colours. Run
`python3 tools/package/make-icons.py` and `python3 ports/web/tools/make-icons.py`
after editing the artwork. These maintainer commands use Pillow. Windows embeds
the multi-resolution ICO in the executable. macOS builds the ICNS up to 1024 pixels.
The Linux archive includes `./install.sh`. It copies the whole release to a versioned
directory under `$XDG_DATA_HOME/ferrite-studio` (normally `~/.local/share/ferrite-studio`)
and installs the launcher. Rerunning the installer for the same version registers the
existing copy, preserving edits to its examples. For portable use,
`./ferrite --install-desktop` registers the current executable in the
user’s applications menu. Both Studio windows use the ID of `ferrite.desktop`.
On Wayland compositors supporting the toplevel icon protocol, they also supply
the pixels directly when launched from a terminal.

## Platform notes

* **Linux:** the tarball includes the application and game resources; `share/` follows the XDG layout
  so it can be copied into `~/.local` or `/usr/local`. Vulkan, ALSA/PulseAudio
  and X11/Wayland libraries come from the system. The 9 December x86-64 PGO candidate imports GLIBC_2.43 on its Gentoo build host. Older glibc distributions need a build against their baseline.
* **Windows:** the release workflow packages native MSVC binaries. The local cross-build script also supports MinGW. From the extracted ZIP, run `.\windows-smoke.ps1 -Desktop` in PowerShell to build the examples, render the 48K demo, and exercise window creation and resizing. The check prints the path to its screenshots and logs. Vulkan comes with the GPU driver.
* **macOS:** Each native runner bundles its architecture’s slice of MoltenVK 1.4.1, signs the app ad hoc, extracts the ZIP and runs the packaged Studio and compiler. The checks compare the bundled game tapes with the stand-alone collection and record hashes after signing. A desktop launch on a Mac and Developer ID notarization are separate qualifications.

Packaged binaries are stripped; the
build in `target/package` keeps line tables so crash backtraces from it stay
readable. The package licence inventory records the dependency versions and licence identifiers for the selected platform.

`macos-check.sh` type-checks the Apple Silicon desktop target with the installed
macOS SDK. On a Mac it asks `xcrun` for the SDK. From Linux, set `SDKROOT`
to a genuine SDK. Linking, signature verification, and opening the app
bundle are separate steps in native macOS qualification.

## Build and check a Linux candidate

The Linux x86-64-v2 Studio build uses fat LTO, one codegen unit, unwind support and a local LLVM instrumentation profile. Less frequently executed dependencies are optimized for size.

For a development workstation with LLVM 22.1 installed, `tools/package/linux-pgo.sh --system-llvm FILE.profdata` builds the optimized Studio with Warp and native Sinclair BASIC using the system LLVM. It writes `target/agent-fast/x86_64-unknown-linux-gnu/release/ferrite` by default and runs `--test-llvm` on that executable. The same switch also works before `--train`. For a distributable build, use the static SDK and run the following commands from the repository root.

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

### Print manuals

The package includes the English A4 `Ferrite-Studio-Manual.pdf` beside the HTML guide. To regenerate it locally, run `python3 tools/package/manual.py dist/docs/Ferrite-Studio-Manual.pdf` at the repository root. The generator uses Python 3, Pycairo, PyGObject with Pango/PangoCairo, Pillow, Pandoc and the DejaVu and Old Standard TT font families. Use `pdfinfo` for the page count and `qpdf --check` for syntax. A packager can set `FERRITE_STUDIO_MANUAL` to that file to use the same proofed PDF on Linux, macOS and Windows. The workshops are authored in `docs/manual/workshops.md`; the reference comes from the project guides and the Kit calling contracts.

Run `python3 tools/package/guide.py dist/docs` to build the offline HTML Programmer's Guide. The standalone game collection builds with `python3 tools/package/games.py dist/Ferrite-Spectrum-Games.zip target/package/release/zxc`. Place these three files alongside the desktop releases to have `check-desktop.py` verify matching manuals and all 24 collection tapes.

Run `python3 tools/package/programming.py dist/docs/Programming-Guides` to typeset the C, BASIC and Game Kit books. The six chapters under `docs/programming/` also feed Studio Help and the HTML guide. The Kit register appendix comes from the public contracts in `games/kit/*.asm`. To check the published listings with a built compiler, run `python3 tools/qualification/programming-guides.py target/package/release/zxc`. Set `FERRITE_PROGRAMMING_GUIDES` to the directory containing the three proofed PDFs to reuse them when packaging.
