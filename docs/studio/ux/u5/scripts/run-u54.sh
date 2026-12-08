#!/bin/bash
# Runs the U5.4 (map editor) screenshot scripts headless and isolated
# (HOME and XDG_* under the scratch folder; no audio, no window).
# Usage: run-u54.sh [BINARY]. Each run starts from a fresh copy of
# games/rooms (its world, gfx/world.zxa: 24 rooms, 12 of them on the 48K)
# with the Kit beside it, so Play from here could build it.
S=${U54_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/k4h}
BIN=${1:-/root/thingy/ferrite/target/agent-k4-h/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
G=$(cd "$D/../../../../../games" && pwd)
R=$S/games/rooms
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/games" && mkdir -p "$R/gfx"
ln -s "$G/kit" "$S/games/kit"
cp "$G/rooms/ferrite-game.toml" "$G/rooms/main.c" "$G/rooms/mirror.asm" "$R/"
cp "$G/rooms/gfx/world.zxa" "$G/rooms/gfx/sprites.anim" "$R/gfx/"
cat > "$S/u54.toml" <<EOT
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
    --config "$S/u54.toml" --open-window "anim:$R/gfx/world.zxa" --script "$D/$script.txt" --script-out "$OUT" "$R" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1000 u5-map-room
run 1600x1000 u5-map-arcs
run 1600x1000 u5-map-rooms
run 1600x1200 u5-map-budget
