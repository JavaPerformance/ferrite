#!/bin/bash
# Runs U7.1's UI scripts (the CodeView widget) headless and isolated (HOME
# and the XDG dirs in a scratch folder), with the demo provider
# (FERRITE_EDITOR_DEMO=1), on a copy of the Game Kit with its C demo plus
# a file of long lines (the real games/kit is not touched), and writes the
# screenshots beside this folder:
#   u71-*-1920.png    1920x1080 window, the Editor in the right dock (~420 px)
#   u71-*-narrow.png  1024x900 window, the Editor in the right dock (~260 px)
#   u71-*-wide.png    1920x1080, the Editor in the bottom dock (~1070 px)
# Usage: run-u71.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-u5-app/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/u71}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
export FERRITE_EDITOR_DEMO=1
run() {
  local script=$1 size=$2 out=$3
  echo "== $script $size"
  # A fresh first run each time (no session from the last run).
  rm -rf "$S/home" "$S/proj" "$S/out/$out"
  mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out" "$S/proj"
  cp -r "$DOCS/../../../../games/kit" "$S/proj/" && rm -rf "$S/proj/kit/demo-c/build"
  {
    echo "; long.asm: lines longer than the pane (U7.1 scrolls them sideways)"
    echo "sprite_table:"
    printf '    db '; for i in $(seq 1 120); do printf '%d,' $((i % 256)); done; echo "0 ; the end of a long sprite line"
    echo "    ld hl,sprite_table   ; a short line about the sprite table"
    printf '    ; a long comment: '; for i in $(seq 1 30); do printf 'sprite frame %d, ' "$i"; done; echo "and the end"
    echo "    ret"
  } > "$S/proj/kit/demo-c/long.asm"
  (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size "$size" \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$out" "$S/proj/kit/demo-c" > "$S/$out.log" 2>&1)
  grep -E 'script|ERROR|WARN|\.bad' "$S/$out.log" | tail -12
}
run u71-tour 1920x1080 1920
run u71-tour 1024x900 narrow
run u71-wide 1920x1080 wide
for f in "$S"/out/1920/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-1920.png"; done
for f in "$S"/out/narrow/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-narrow.png"; done
for f in "$S"/out/wide/*.png; do cp "$f" "$DOCS/$(basename "${f%.png}")-wide.png"; done
