#!/bin/bash
# Runs the U5.6 (vector studio) screenshot scripts headless and isolated
# (HOME and XDG_* under the scratch folder; no audio, no window), at a
# wide and a narrow size. Usage: run-vector.sh [BINARY]. Each run starts
# from a fresh copy of games/vector (its models) with the Kit beside it,
# and the demo title picture (demo/title.zxa) in its gfx/.
S=${VECTOR_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u56/ui}
BIN=${1:-/root/thingy/ferrite/target/agent-m8/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
G=$(cd "$D/../../../../../games" && pwd)
R=$S/games/vector
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/games" && mkdir -p "$R/gfx" "$R/gen" "$R/models"
ln -s "$G/kit" "$S/games/kit"
cp "$G/vector/ferrite-game.toml" "$G/vector/main.asm" "$G/vector/config.asm" "$R/"
cp "$G/vector/models/"*.toml "$R/models/"
cp "$G/saltglass/models/crawler.toml" "$R/models/"
cp "$G/vector/gen/"*.asm "$R/gen/"
cp "$D/../demo/title.zxa" "$R/gfx/"
cat > "$S/vector.toml" <<EOT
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
run() { # size script file
  local size=$1 script=$2 file=$3
  echo "== $script ($size)"
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/vector.toml" --open-window "anim:$R/$file" --script "$D/$script.txt" --script-out "$OUT" "$R" 2>&1 \
    | grep -E 'script|^line|error|bad' | tail -6
}
run 1600x1000 vector-wide models/heron.toml
run 1600x1300 vector-wide-opt models/crawler.toml
run 760x900 vector-narrow models/heron.toml
run 1600x1000 vector-picture-wide gfx/title.zxa
run 760x900 vector-picture-narrow gfx/title.zxa
