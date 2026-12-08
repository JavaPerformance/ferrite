#!/bin/bash
# Runs U7.2's UI scripts (several cursors, folding, the minimap, split
# views) headless and isolated (HOME and the XDG dirs in a scratch folder),
# on a copy of the Game Kit's C demo with copies of two more game files
# (the Kit's util.asm and Skerry's BASIC main.bas; games/ is not touched),
# and writes the screenshots beside this folder:
#   u72-*-1920.png    1920x1080 window, the Editor in the right dock (~420 px)
#   u72-*-narrow.png  1024x900 window, the Editor in the right dock (~260 px)
#   u72-*-wide.png    1920x1080, the Editor in the bottom dock (~1070 px)
# Usage: run-u72.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-u5-app/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/u72}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
GAMES=$(cd "$DOCS/../../../../games" && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
run() {
  local script=$1 size=$2 out=$3
  echo "== $script $size"
  # A fresh first run each time (no session from the last run).
  rm -rf "$S/home" "$S/proj" "$S/out/$out"
  mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out" "$S/proj"
  cp -r "$GAMES/kit" "$S/proj/" && rm -rf "$S/proj/kit/demo-c/build"
  cp "$GAMES/kit/util.asm" "$S/proj/kit/demo-c/util.asm"
  cp "$GAMES/skerry-bas/main.bas" "$S/proj/kit/demo-c/skerry.bas"
  (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size "$size" \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$out" "$S/proj/kit/demo-c" > "$S/$out.log" 2>&1)
  grep -E 'script|ERROR|WARN|\.bad' "$S/$out.log" | tail -12
}
run u72-tour 1920x1080 1920
run u72-tour 1024x900 narrow
run u72-wide 1920x1080 wide
for f in "$S"/out/1920/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-1920.png"; done
for f in "$S"/out/narrow/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-narrow.png"; done
for f in "$S"/out/wide/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-wide.png"; done
