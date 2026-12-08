#!/bin/bash
# Runs U1.3's UI script headless and isolated (HOME and the XDG dirs in a
# scratch folder; the user's settings are not read or written), with a
# layout like the user's (layout.toml), on a copy of games/dodge with the
# built-in demo game running (--play-glimmerwood), at
# 1920x1080 and 1366x768, and copies the screenshots beside this folder
# (the 1366x768 ones with "-1366" in their names).
# Usage: run-u13.sh [BINARY] [SCRATCH]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/u13/shots}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
GAMES=$(cd "$DOCS/../../../../games" && pwd)
for size in 1920x1080 1366x768; do
  R=$S/$size
  export HOME=$R/home XDG_CONFIG_HOME=$R/home/.config XDG_DATA_HOME=$R/home/.local/share
  export XDG_CACHE_HOME=$R/home/.cache XDG_STATE_HOME=$R/home/.local/state
  rm -rf "$R"
  mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$R/out" "$R/proj"
  cp "$DOCS/scripts/layout.toml" "$R/ferrite.toml"
  cp -r "$GAMES/dodge" "$R/proj/" && rm -rf "$R/proj/dodge/build"
  (cd "$R" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --size "$size" --config "$R/ferrite.toml" \
    --play-glimmerwood --script "$DOCS/scripts/u13-tour.txt" --script-out "$R/out" "$R/proj/dodge" > "$R/u13.log" 2>&1)
  echo "== $size"
  grep -E 'script|ERROR|line [0-9]+:' "$R/u13.log" | tail -12
  suffix=""
  [ "$size" = 1366x768 ] && suffix="-1366"
  for f in "$R"/out/*.png; do
    b=$(basename "$f" .png)
    cp "$f" "$DOCS/$b$suffix.png"
  done
done
