#!/bin/bash
# Runs the U5.5 (isometric room editor) screenshot scripts headless and
# isolated (HOME and XDG_* under the scratch folder; no audio, no
# window), at a wide and a narrow size. Usage: run-iso.sh [BINARY]. Each
# run starts from a fresh copy of games/cogwhistle (its rooms,
# gfx/cogwhistle.zxa) with the Kit beside it.
S=${ISO_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/k8/ui}
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
G=$(cd "$D/../../../../../games" && pwd)
R=$S/games/cogwhistle
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/games" && mkdir -p "$R/gfx" "$R/gen"
ln -s "$G/kit" "$S/games/kit"
cp "$G/cogwhistle/ferrite-game.toml" "$G/cogwhistle/main.c" "$G/cogwhistle/data.asm" "$R/"
cp "$G/cogwhistle/gfx/cogwhistle.zxa" "$R/gfx/"
cp "$G/cogwhistle/gen/"*.asm "$R/gen/"
cat > "$S/iso.toml" <<EOT
[ui.layout]
mode = "studio"

[ui.layout.left]
tabs = ["project"]
active = "project"
size = 260.0
expanded = false

[ui.layout.bottom]
tabs = ["studio"]
active = "studio"
size = 860.0
expanded = true
EOT
run() { # size script
  local size=$1 script=$2
  echo "== $script ($size)"
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/iso.toml" --open-window "anim:$R/gfx/cogwhistle.zxa" --script "$D/$script.txt" --script-out "$OUT" "$R" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1000 iso-wide
run 760x900 iso-narrow
