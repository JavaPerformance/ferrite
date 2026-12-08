#!/bin/bash
# Runs U7.3c's UI script (untitled tabs: the language detected from the
# text, the status line's language menu, the flood guard) headless and
# isolated (HOME and the XDG dirs in a scratch folder), on a copy of the
# Game Kit with its C demo (the real games/kit is not touched). The
# untitled tab is the user's case: the demo's main.c as the old single
# buffer (the data folder's assembler.asm, no session yet). Writes the
# screenshots beside this folder (u73c-*-1920.png, the Editor in the right
# dock).
# Usage: run-u73c.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-lang/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/u73c}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
unset FERRITE_EDITOR_DEMO
rm -rf "$S/home" "$S/proj" "$S/out"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/ferrite" "$S/out" "$S/proj"
cp -r "$DOCS/../../../../games/kit" "$S/proj/" && rm -rf "$S/proj/kit/demo-c/build"
cp "$S/proj/kit/demo-c/main.c" "$XDG_DATA_HOME/ferrite/assembler.asm"
(cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 \
  --script "$DOCS/scripts/u73c-untitled.txt" --script-out "$S/out" "$S/proj/kit/demo-c" > "$S/u73c.log" 2>&1)
grep -E 'script|ERROR|WARN|\.bad' "$S/u73c.log" | tail -12
for f in "$S"/out/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-1920.png"; done
