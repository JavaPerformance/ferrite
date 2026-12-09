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
    if [[ -n "$target" ]]; then
        cargo+=(+stable)
        platform=(--target "$target")
    fi
    if [[ -n "${FERRITE_LINUX_STUDIO:-}" && "$(uname -s)" == Linux && -z "$target" ]]; then
        if [[ $# != 0 || ! -x "$FERRITE_LINUX_STUDIO" ]]; then
            echo "FERRITE_LINUX_STUDIO must name the prebuilt executable; build flags belong to its build." >&2
            return 1
        fi
    else
        (cd "$APP" && "${cargo[@]}" build --locked --release "${platform[@]}" "$@")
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
        if [[ "$tool" == ferrite && -z "$suffix" && "$(uname -s)" == Linux ]]; then
            source="${FERRITE_LINUX_STUDIO:-$source}"
        fi
        install -m 755 "$source" "$bin/$tool$suffix"
        "$strip_tool" -S "$bin/$tool$suffix"
    done
}

install_resources() {
    local dest="$1" web="${FERRITE_WEB_PORT:-$ROOT/ports/web/dist}"
    for file in index.html js/release.js pkg/ferrite_web.js pkg/ferrite_web_bg.wasm; do
        [[ -s "$web/$file" ]] || { echo "Missing $web/$file. Run ports/web/build.sh first." >&2; return 1; }
    done
    mkdir -p "$dest/games/kit/tests"
    python3 "$ROOT/tools/package/guide.py" "$dest"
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
    python3 "$ROOT/tools/package/anthology.py" "$ROOT/games/anthology" "$dest/games/anthology" "$host_zxc"
}

# Notices every package carries: the ROM permission and the dependency licences.
notices() {
    local out="$1" target="${2:-}"
    mkdir -p "$out"
    cp "$ROOT/roms/README.copyright" "$out/ROMS-COPYRIGHT.txt"
    cp "$ROOT/tools/package/PACKAGE-README.md" "$out/README.md"
    local -a platform=() cargo=(cargo)
    if [[ -n "$target" ]]; then platform=(--target "$target"); cargo+=(+stable); fi
    {
        (cd "$APP" && "${cargo[@]}" tree --locked -e normal --prefix none --format '{p} {l}' "${platform[@]}") || return 1
        (cd "$ROOT" && "${cargo[@]}" tree --locked -e normal --prefix none --format '{p} {l}' "${platform[@]}" -p ferrite-ai -p zxc -p zx-lang-lsp) || return 1
    } | sed -E 's/ \(\*\)$//; s@ \(/[^)]*\)@@g' | sort -u > "$out/THIRD-PARTY-LICENSES.txt"
}
