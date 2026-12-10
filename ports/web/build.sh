#!/bin/sh
# Build the web version into ports/web/dist/ (static files: serve the folder
# over HTTP(S), e.g. `python3 -m http.server --bind 127.0.0.1 8080 -d dist`).
#
# Needs: rustup's stable toolchain with the wasm32-unknown-unknown target,
# the wasm-bindgen CLI of exactly the version in Cargo.toml (0.2.126), and
# python3 (for the service worker's file list). wasm-opt (binaryen) is used
# if it is installed. No npm/node build chain.
set -eu
cd "$(dirname "$0")"

web_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
studio_version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../crates/ferrite/Cargo.toml | head -1)
if [ -z "$web_version" ] || [ "$web_version" != "$studio_version" ]; then
    echo "The web player version ($web_version) must match Ferrite Studio ($studio_version)." >&2
    exit 1
fi

WASM_BINDGEN=${WASM_BINDGEN:-wasm-bindgen}
want=$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' Cargo.toml)
have=$("$WASM_BINDGEN" --version | awk '{print $2}')
if [ "$want" != "$have" ]; then
    echo "wasm-bindgen CLI is $have but Cargo.toml pins $want:" >&2
    echo "  cargo install wasm-bindgen-cli --version $want" >&2
    exit 1
fi

cargo "+${FERRITE_RUST_TOOLCHAIN:-stable}" build --locked --release --target wasm32-unknown-unknown
wasm=${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/ferrite_web.wasm

# An explicit output must be new so a release build preserves earlier candidates.
if [ -n "${FERRITE_WEB_DIST:-}" ]; then
    out=$FERRITE_WEB_DIST
    mkdir -p "$(dirname "$out")"
    mkdir "$out"
else
    out=dist
    rm -rf "$out"
fi
mkdir -p "$out/pkg" "$out/js" "$out/icons" "$out/games"
"$WASM_BINDGEN" --target web --no-typescript --out-dir "$out/pkg" "$wasm"

if command -v wasm-opt >/dev/null 2>&1; then
    echo "wasm-opt: $(wasm-opt --version)"
    wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
        --enable-mutable-globals --enable-reference-types --enable-multivalue \
        "$out/pkg/ferrite_web_bg.wasm" -o "$out/pkg/ferrite_web_bg.opt.wasm"
    mv "$out/pkg/ferrite_web_bg.opt.wasm" "$out/pkg/ferrite_web_bg.wasm"
else
    echo "wasm-opt not found: skipping (optional)"
fi

cp web/index.html web/style.css web/manifest.webmanifest "$out/"
cp web/js/*.js "$out/js/"
cp web/icons/*.png "$out/icons/"
for s in 32 48 64 128 256 512; do
    cp "../../tools/package/assets/ferrite-$s.png" "$out/icons/"
done
cp ../../LICENSE "$out/LICENSE"
cp ../../roms/README.copyright "$out/README.copyright"

# The built-in demo game (Menu > Play Glimmerwood; web/js/demo.js): served
# from the app's own origin and, being in "$out/", precached for offline play.
game=../../games/showcase/glimmerwood.tzx
if [ "$(head -c 7 "$game" 2>/dev/null)" != "ZXTape!" ]; then
    echo "$game is missing or not a .tzx (build it: see games/showcase/README.md)" >&2
    exit 1
fi
cp "$game" "$out/games/glimmerwood.tzx"

# Service worker: every file of the build, and a version hash of their
# contents (a new build replaces the offline cache).
python3 -I - "$out" web/sw.js <<'EOF'
import hashlib, json, pathlib, sys
dist = pathlib.Path(sys.argv[1])
files = sorted(p for p in dist.rglob("*") if p.is_file() and p.name != "sw.js")
h = hashlib.sha256()
for p in files:
    h.update(str(p.relative_to(dist)).encode())
    h.update(hashlib.sha256(p.read_bytes()).digest())
names = ["./"] + ["./" + str(p.relative_to(dist)) for p in files]
sw = pathlib.Path(sys.argv[2]).read_text()
sw = sw.replace("'__VERSION__'", json.dumps(h.hexdigest()[:16])).replace("__FILES__", json.dumps(names, indent=2))
(dist / "sw.js").write_text(sw)
print(f"service worker: {len(names)} entries, version {h.hexdigest()[:16]}")
EOF

ls -l "$out/pkg/ferrite_web_bg.wasm" | awk '{printf "ferrite_web_bg.wasm: %d bytes\n", $5}'
if command -v gzip >/dev/null 2>&1; then
    gzip -9c "$out/pkg/ferrite_web_bg.wasm" | wc -c | awk '{printf "  gzipped: %d bytes\n", $1}'
fi
echo "built: $(cd "$out" && pwd)"
