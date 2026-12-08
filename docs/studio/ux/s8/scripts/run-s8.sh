#!/bin/bash
# Runs S8's UI scripts ("Why did it crash?") headless and isolated (HOME
# and the XDG dirs in a scratch folder), on two small projects written
# here from crates/zx-crash's constructed crashes (the real games/ are
# not touched): bar, assembly, whose draw_bar pushes HL and never pops
# it; and wave, C, whose spawn_wave writes past the end of a local array
# over its return address. The screenshots go beside this folder.
# Usage: run-s8.sh [BINARY] [SCRATCH] [SCRIPT...]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/s8/ux}
shift 2 2>/dev/null
DOCS=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$DOCS/../../../.." && pwd)
FIX=$ROOT/crates/zx-crash/tests/fixtures
project() { # NAME SOURCE FIXTURE
  rm -rf "$S/proj/$1" && mkdir -p "$S/proj/$1"
  cat > "$S/proj/$1/ferrite-game.toml" <<TOML
name    = "$1"
model   = "48k"
source  = "$2"
formats = ["tap"]
TOML
  cp "$FIX/$3" "$S/proj/$1/$2"
}
project bar main.asm imbalance.asm
project wave main.c overrun.c
# The play report's target: a copy of Swarm with the Kit beside it (its
# manifest's Kit path is ../kit), without their build/ and tmp/.
rm -rf "$S/proj/swarm" "$S/proj/kit"
cp -r "$ROOT/games/swarm" "$ROOT/games/kit" "$S/proj/"
rm -rf "$S/proj/swarm/build" "$S/proj/swarm/tmp" "$S/proj/kit/build" "$S/proj/kit/tmp"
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
for s in ${@:-s8-asm s8-c s8-report}; do
  case $s in
    s8-asm) run s8-asm bar "--open-window project-run" ;;
    s8-c) run s8-c wave "--open-window project-run" ;;
    s8-report) run s8-report swarm "--open-window play-report" ;;
  esac
done
