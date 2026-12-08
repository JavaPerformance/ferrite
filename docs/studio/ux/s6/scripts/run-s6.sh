#!/bin/bash
# Runs S6's UI scripts (the Memory budget tab and the Editor's bytes
# column) headless and isolated (HOME and the XDG dirs in a scratch
# folder), on copies of the games (the real games/ are not touched):
# Saltglass (48K) and Glimmerwood 2 (128K, banked; its gen/ assets are
# written by `S6_OUT=DIR cargo test -p ferrite-games --test s6_memmap --
# --ignored`). The screenshots go beside this folder.
# Usage: run-s6.sh [BINARY] [SCRATCH] [SCRIPT...]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/s6}
shift 2 2>/dev/null
DOCS=$(cd "$(dirname "$0")/.." && pwd)
# The copies (once): Glimmerwood 2 with its gen/ assets and the Kit, and
# Saltglass beside them (its manifest's Kit path is ../kit).
if [ ! -d "$S/proj/glimmerwood2" ]; then
  mkdir -p "$S/proj"
  (cd "$DOCS/../../../.." && S6_OUT="$S/proj" CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-target/agent-m3} \
    nice -n 10 cargo test -j 8 -p ferrite-games --test s6_memmap -- --ignored --test-threads 8 > /dev/null)
  cp -r "$DOCS/../../../../games/saltglass" "$S/proj/" && rm -rf "$S/proj/saltglass/build" "$S/proj/saltglass/tests"
fi
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
run() {
  local script=$1 game=$2 extra=$3
  echo "== $script $game"
  rm -rf "$S/home" "$S/out/$script" "$S/proj/$game/build"
  mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out"
  (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 $extra \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$script" "$S/proj/$game" > "$S/$script.log" 2>&1)
  grep -E 'script|ERROR|WARN|\.bad' "$S/$script.log" | tail -12
  # Only a clean run's shots replace the ones here.
  if grep -q 'script_failures=0' "$S/$script.log"; then
    cp "$S"/out/$script/*.png "$DOCS/"
  else
    echo "$script failed: shots left in $S/out/$script"
  fi
}
for s in ${@:-s6-map-48k s6-map-128k s6-move s6-gutter}; do
  case $s in
    s6-map-48k) run s6-map-48k saltglass ;;
    s6-map-128k) run s6-map-128k glimmerwood2 ;;
    s6-move) run s6-move glimmerwood2 "--open-window mem-budget:move=hot1:4" ;;
    s6-gutter) run s6-gutter saltglass ;;
  esac
done
