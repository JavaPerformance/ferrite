#!/bin/bash
# Runs the Editor's (U7.0) UI scripts headless and isolated (HOME and the
# XDG dirs in a scratch folder), on a copy of the Game Kit with its C demo
# (the scripts type into main.c; the real games/kit is not touched), and
# writes the screenshots beside this folder:
#   *-1920.png    1920x1080 window, the Editor in the right dock (~420 px)
#   *-narrow.png  1024x900 window, the Editor in the right dock (~260 px)
#   editor-08..10-wide-*.png  1920x1080, the Editor in the bottom dock (~1070 px)
# Usage: run-editor.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-m3-app/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/editor}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out"
rm -rf "$S/proj" && mkdir -p "$S/proj" && cp -r "$DOCS/../../../../games/kit" "$S/proj/" && rm -rf "$S/proj/kit/demo-c/build"
run() {
  local script=$1 size=$2 out=$3
  echo "== $script $size"
  rm -rf "$S/out/$out"
  (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size "$size" \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$out" "$S/proj/kit/demo-c" 2>&1) \
    | grep -E 'script|ERROR' | tail -8
}
run editor-tour 1920x1080 1920
run editor-tour 1024x900 narrow
run editor-wide-pane 1920x1080 wide
for f in "$S"/out/1920/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-1920.png"; done
for f in "$S"/out/narrow/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-narrow.png"; done
cp "$S"/out/wide/*.png "$DOCS/"
