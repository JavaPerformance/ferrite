#!/bin/bash
# Runs the K7 flight editors' screenshot scripts headless and isolated
# (HOME and XDG_* under the scratch folder; no audio, no window), at a
# wide and a narrow size. Usage: run-flight.sh [BINARY] [SCRIPT...]. Each
# run starts from a fresh copy of games/skerry (its sources, gen/ and
# gfx/skerry.zxa: the world, the Tern, the panel and the pilot's
# recording) with the Kit beside it.
S=${FLIGHT_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/k7c/ui}
BIN=${1:-/root/thingy/ferrite/target/agent-u5-app/debug/ferrite}
shift
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
G=$(cd "$D/../../../../../games" && pwd)
R=$S/games/skerry
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/games" && mkdir -p "$R/gfx" "$R/gen"
ln -s "$G/kit" "$S/games/kit"
cp "$G/skerry/ferrite-game.toml" "$G/skerry/main.c" "$G/skerry/data.asm" "$G/skerry/mirror.asm" "$G/skerry/cold.asm" "$R/"
cp "$G/skerry/gfx/skerry.zxa" "$R/gfx/"
cp "$G/skerry/gen/"*.asm "$R/gen/"
cat > "$S/flight.toml" <<EOT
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
    --config "$S/flight.toml" --open-window "anim:$R/gfx/skerry.zxa" --script "$D/$script.txt" --script-out "$OUT" "$R" 2>&1 \
    | grep -E 'script|^line|error|\.bad' | tail -6
}
if [ $# -gt 0 ]; then
  for s in "$@"; do
    case $s in *narrow*) run 760x900 "$s" ;; *) run 1600x1000 "$s" ;; esac
  done
else
  run 1600x1000 flight-wide
  run 760x900 flight-narrow
fi
