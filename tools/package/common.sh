# Shared by the packaging scripts.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP="$ROOT/crates/ferrite"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$APP/Cargo.toml" | head -1)"
DIST="${FERRITE_DIST:-$ROOT/dist}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/package}"
mkdir -p "$DIST"
DIST=$(cd "$DIST" && pwd)
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd)

# The desktop, command-line compiler, LSP, and local MCP are shipped together.
# Extra feature flags belong to the desktop workspace only.
build_package() {
    local target="$1"
    shift
    local -a cargo=(cargo) platform=()
    if [[ -n "${FERRITE_NATIVE_BIN_DIR:-}" ]]; then
        if [[ $# != 0 || ! -d "$FERRITE_NATIVE_BIN_DIR" || -n "${FERRITE_LINUX_STUDIO:-}" ]]; then
            echo "Supply the native PGO output directory without build flags or a Studio override." >&2
            return 1
        fi
        return
    fi
    if [[ -n "$target" ]]; then
        cargo+=(+stable)
        platform=(--target "$target")
    fi
    if [[ -n "${FERRITE_LINUX_STUDIO:-}" && "$(uname -s)" == Linux && -z "$target" ]]; then
        if [[ $# != 0 || ! -x "$FERRITE_LINUX_STUDIO" ]]; then
            echo "FERRITE_LINUX_STUDIO must name the prebuilt executable; build flags belong to its build." >&2
            return 1
        fi
    elif [[ -n "${FERRITE_WINDOWS_RESOURCE:-}" && "$target" == x86_64-pc-windows-gnu ]]; then
        (cd "$APP" && "${cargo[@]}" rustc --locked --release "${platform[@]}" --bin ferrite --features llvm-static "$@" \
            -- -C "link-arg=$FERRITE_WINDOWS_RESOURCE")
    else
        (cd "$APP" && "${cargo[@]}" build --locked --release --features llvm-static "${platform[@]}" "$@")
    fi
    local -a link=()
    # Some cross GCC builds keep the unwinder in libgcc.a. Rust also asks
    # for it by its split-library name when linking Windows executables.
    if [[ "$target" == x86_64-pc-windows-gnu ]] &&
       [[ "$(x86_64-w64-mingw32-gcc -print-file-name=libgcc_eh.a)" == libgcc_eh.a ]]; then
        local runtime="$CARGO_TARGET_DIR/$target/link-runtime"
        mkdir -p "$runtime"
        ln -sf "$(x86_64-w64-mingw32-gcc -print-libgcc-file-name)" "$runtime/libgcc_eh.a"
        link=(-L "native=$runtime")
    fi
    local pair
    for pair in zxc:zxc zx-lang-lsp:zx-lang-server ferrite-ai:ferrite-mcp; do
        (cd "$ROOT" && "${cargo[@]}" rustc --locked --release "${platform[@]}" \
            -p "${pair%:*}" --bin "${pair#*:}" -- "${link[@]}")
    done
}

install_tools() {
    local bin="$1" from="$2" suffix="$3" strip_tool="$4"
    mkdir -p "$bin"
    local tool source
    for tool in ferrite zxc zx-lang-server ferrite-mcp; do
        source="$from/$tool$suffix"
        if [[ -n "${FERRITE_NATIVE_BIN_DIR:-}" ]]; then
            source="$FERRITE_NATIVE_BIN_DIR/$tool$suffix"
        elif [[ "$tool" == ferrite && -z "$suffix" && "$(uname -s)" == Linux ]]; then
            source="${FERRITE_LINUX_STUDIO:-$source}"
        fi
        install -m 755 "$source" "$bin/$tool$suffix"
        if [[ -z "${FERRITE_NATIVE_BIN_DIR:-}" ]]; then
            "$strip_tool" -S "$bin/$tool$suffix"
        fi
    done
    python3 "$ROOT/tools/package/llvm_sdk.py" --check-studio "$bin/ferrite$suffix"
    if [[ -z "$suffix" && "$(uname -s)" == Linux ]]; then
        "$bin/ferrite" --test-llvm
    fi
}

install_resources() {
    local dest="$1" web="${FERRITE_WEB_PORT:-$ROOT/ports/web/dist}"
    for file in index.html js/release.js pkg/ferrite_web.js pkg/ferrite_web_bg.wasm; do
        [[ -s "$web/$file" ]] || { echo "Missing $web/$file. Run ports/web/build.sh first." >&2; return 1; }
    done
    mkdir -p "$dest/games/kit/tests"
    mkdir -p "$dest/screenshots"
    install -m 644 "$ROOT"/docs/screenshots/{cinder-convoy-studio,game-library,graphics-rooms,music-scopes}.png "$dest/screenshots/"
    if [[ -n "${FERRITE_PROGRAMMERS_GUIDE:-}" ]]; then
        install -m 644 "$FERRITE_PROGRAMMERS_GUIDE" "$dest/Programmers-Guide.html"
    else
        python3 "$ROOT/tools/package/guide.py" "$dest"
    fi
    if [[ -n "${FERRITE_PROGRAMMING_GUIDES:-}" ]]; then
        install -d "$dest/Programming-Guides"
        install -m 644 "$FERRITE_PROGRAMMING_GUIDES"/Ferrite-{C,BASIC,Game-Kit}-Guide.pdf "$dest/Programming-Guides/"
    else
        "${FERRITE_PDF_PYTHON:-python3}" "$ROOT/tools/package/programming.py" "$dest/Programming-Guides"
    fi
    install -m 644 "$ROOT/docs/studio/AI-REFERENCE.md" "$dest/AI-REFERENCE.md"
    install -m 644 "$ROOT/tools/package/AGENTS.md" "$dest/AGENTS.md"
    if [[ -n "${FERRITE_STUDIO_MANUAL:-}" ]]; then
        install -m 644 "$FERRITE_STUDIO_MANUAL" "$dest/Ferrite-Studio-Manual.pdf"
    else
        python3 "$ROOT/tools/package/manual.py" "$dest/Ferrite-Studio-Manual.pdf"
    fi
    cp -R "$web" "$dest/web-port"
    cp "$ROOT"/games/kit/*.asm "$ROOT/games/kit/README.md" "$dest/games/kit/"
    cp "$ROOT"/games/kit/tests/*.toml "$dest/games/kit/tests/"
    for example in demo demo-c demo-bas; do
        mkdir -p "$dest/games/kit/$example"
        cp "$ROOT/games/kit/$example/ferrite-game.toml" "$ROOT/games/kit/$example"/main.* "$dest/games/kit/$example/"
        cp -R "$ROOT/games/kit/$example/gen" "$dest/games/kit/$example/"
        if [[ "$example" != demo ]]; then
            cp "$ROOT/games/kit/$example"/{data,mirror}.asm "$dest/games/kit/$example/"
        fi
    done
    local host_zxc="${FERRITE_HOST_ZXC:-$CARGO_TARGET_DIR/release/zxc}"
    if [[ -z "${FERRITE_HOST_ZXC:-}" ]]; then
        (cd "$ROOT" && cargo build --locked --release -p zxc --bin zxc)
    fi
    python3 "$ROOT/tools/package/anthology.py" "$ROOT/games/anthology" "$dest/games/anthology" "$host_zxc" \
        --bonus "$ROOT/games/cinder-convoy" --examples "$ROOT/games/examples"

    local showcase="$dest/games/showcase"
    mkdir -p "$showcase"
    cp "$ROOT"/games/showcase/{*.asm,ferrite-game.toml} "$showcase/"
    # The source checkout follows the game's controls with historical build and
    # developer-machine notes. Give installed users their own build command.
    sed '/^## Building$/,$d' "$ROOT/games/showcase/README.md" > "$showcase/README.md"
    cat >> "$showcase/README.md" <<'SHOWCASE'
## Build and play

Open this folder's `ferrite-game.toml` in Ferrite Studio and choose **Build & Run**.
From the package directory, run `./zxc build games/showcase` on Linux or
`.\zxc.exe build games\showcase` in Windows PowerShell. Both tapes are in
`games/showcase/build`. Use the 128K model for the AY soundtrack.

The [Programmer's Guide](../../Programmers-Guide.html) explains the game code
and the Kit's graphics, sound and input routines.
SHOWCASE
    cp -R "$ROOT"/games/showcase/{gen,tests} "$showcase/"
    "$host_zxc" build "$showcase"
    cmp "$showcase/build/glimmerwood.tap" "$ROOT/games/showcase/glimmerwood.tap"
    cmp "$showcase/build/glimmerwood.tzx" "$ROOT/games/showcase/glimmerwood.tzx"
    cmp "$showcase/build/glimmerwood.tzx" "$web/games/glimmerwood.tzx"
}

# Notices every package carries: the ROM permission and the dependency licences.
notices() {
    local out="$1" target="${2:-}"
    mkdir -p "$out"
    local llvm_notice
    if [[ -n "${FERRITE_NATIVE_BIN_DIR:-}" ]]; then
        llvm_notice="$FERRITE_NATIVE_BIN_DIR/LLVM-NOTICES.txt"
    else
        llvm_notice="${LLVM_SYS_221_PREFIX:?Set LLVM_SYS_221_PREFIX to the release SDK}/share/ferrite/LLVM-NOTICES.txt"
    fi
    install -m 644 "$llvm_notice" "$out/LLVM-NOTICES.txt"
    install -d "$out/licenses/boriel"
    install -m 644 "$ROOT"/licenses/boriel/{README.md,AGPL-3.0.txt} "$out/licenses/boriel/"
    install -m 644 "$ROOT/LICENSE" "$out/LICENSE"
    cp "$ROOT/roms/README.copyright" "$out/ROMS-COPYRIGHT.txt"
    cp "$ROOT/tools/package/PACKAGE-README.md" "$out/README.md"
    cp "$ROOT/RELEASE-NOTES.md" "$out/RELEASE-NOTES.md"
    local -a platform=() cargo=(cargo)
    if [[ -n "$target" ]]; then
        platform=(--target "$target")
        if [[ -z "${FERRITE_NATIVE_BIN_DIR:-}" ]]; then cargo+=(+stable); fi
    fi
    {
        (cd "$APP" && "${cargo[@]}" tree --features llvm-static --locked -e normal --prefix none --format '{p} {l}' "${platform[@]}") || return 1
        (cd "$ROOT" && "${cargo[@]}" tree --locked -e normal --prefix none --format '{p} {l}' "${platform[@]}" -p ferrite-ai -p zxc -p zx-lang-lsp) || return 1
    } | sed -E 's/ \(\*\)$//; s@ \(/[^)]*\)@@g' | sort -u > "$out/THIRD-PARTY-LICENSES.txt"
    local triple="${target:-$(rustc -vV | sed -n 's/^host: //p')}"
    python3 "$ROOT/tools/package/notices.py" "$out/THIRD-PARTY-LICENSES.txt" "$triple" "${cargo[@]}" > "$out/THIRD-PARTY-NOTICES.txt"
}
