#!/bin/bash
# Runs the K10 course editor's screenshot scripts headless and isolated
# (HOME and XDG_* under the scratch folder; no audio, no window), at a
# wide and a narrow size. Usage: run-road.sh [BINARY] [SCRIPT...]. Each
# run starts from a fresh copy of games/tideway (its sources, gen/ and
# gfx/tideway.zxa: the course) with the Kit beside it.
S=${ROAD_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/k10b/ui}
BIN=${1:-/root/thingy/ferrite/target/agent-m8/debug/ferrite}
shift
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
G=$(cd "$D/../../../../../games" && pwd)
R=$S/games/tideway
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/games" && mkdir -p "$R/gfx" "$R/gen"
ln -s "$G/kit" "$S/games/kit"
cp "$G/tideway/ferrite-game.toml" "$G/tideway/main.c" "$G/tideway/data.asm" "$G/tideway/mirror.asm" "$G/tideway/cold.asm" "$R/"
cp "$G/tideway/gfx/tideway.zxa" "$R/gfx/"
cp "$G/tideway/gen/"*.asm "$R/gen/"
cat > "$S/road.toml" <<EOT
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
    --config "$S/road.toml" --open-window "anim:$R/gfx/tideway.zxa" --script "$D/$script.txt" --script-out "$OUT" "$R" 2>&1 \
    | grep -E 'script|^line|error|\.bad' | tail -6
}
if [ $# -gt 0 ]; then
  for s in "$@"; do
    case $s in *narrow*) run 760x900 "$s" ;; *) run 1600x1000 "$s" ;; esac
  done
else
  run 1600x1000 road-wide
  run 760x900 road-narrow
fi
