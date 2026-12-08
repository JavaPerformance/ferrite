#!/bin/bash
# Runs U7.4's UI script (word wrap, signature help, quick fixes, four
# views) headless and isolated (HOME and the XDG dirs in a scratch
# folder), on a copy of the Game Kit with its C demo (the real games/kit
# is not touched), and writes the screenshots beside this folder:
#   u74-*.png  1920x1080 window (word wrap: the right dock; the rest: the
#              Editor in the bottom dock, ~1900 px wide)
# Usage: run-u74.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/u74/shots}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
unset FERRITE_EDITOR_DEMO
rm -rf "$S/home" "$S/proj" "$S/out"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out" "$S/proj"
cp -r "$DOCS/../../../../games/kit" "$S/proj/" && rm -rf "$S/proj/kit/demo-c/build"
(cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 \
  --script "$DOCS/scripts/u74-tour.txt" --script-out "$S/out" "$S/proj/kit/demo-c" > "$S/u74.log" 2>&1)
grep -E 'script|ERROR|WARN|\.bad' "$S/u74.log" | tail -20
for f in "$S"/out/*.png; do cp "$f" "$DOCS/$(basename "$f")"; done
