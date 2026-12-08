# Shared by the packaging scripts.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP="$ROOT/crates/ferrite"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$APP/Cargo.toml" | head -1)"
DIST="$ROOT/dist"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/package}"
mkdir -p "$DIST"

# Notices every package carries: the ROM permission and the dependency licences.
notices() {
    local out="$1" target="${2:-}"
    mkdir -p "$out"
    cp "$ROOT/roms/README.copyright" "$out/ROMS-COPYRIGHT.txt"
    cp "$ROOT/README.md" "$out/README.md"
    (cd "$APP" && cargo tree -e normal --prefix none --format '{p} {l}' ${target:+--target "$target"} 2>/dev/null \
        | sed 's/ (\*)$//; s/^(proc-macro) //' | grep -v '^ferrite\|^zx\|^z80' | sort -u) > "$out/THIRD-PARTY-LICENSES.txt"
}
