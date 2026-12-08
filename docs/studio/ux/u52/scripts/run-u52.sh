#!/bin/bash
# Runs the U5.2 screenshot scripts headless and isolated (HOME and XDG_*
# under the scratch folder; no audio, no window). Usage: run-u52.sh [BINARY]
# The project is a copy of Swarm made by make-swarm-copy.py in the scratch
# folder (games/ is only read): its colours come from colours.asm, the
# plan the clash studio edits and the game assembles.
S=${U52_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u52}
BIN=${1:-/root/thingy/ferrite/target/agent-m8/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
REPO=$(cd "$D/../../../../.." && pwd)
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
cat > "$S/u52.toml" <<EOT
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
size = 700.0
expanded = true
EOT
run() { # size script
  local size=$1 script=$2
  # U52_ONLY="u52-live u52-heat": only those.
  [ -n "$U52_ONLY" ] && [[ " $U52_ONLY " != *" $script "* ]] && return
  echo "== $script ($size)"
  # A fresh copy each run: the scripts save plans and record sessions.
  python3 -I "$D/make-swarm-copy.py" "$REPO" "$S/copy" > /dev/null || exit 1
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/u52.toml" --open-window clash --script "$D/$script.txt" --script-out "$OUT" "$S/copy/swarm" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1150 u52-plan
run 1600x1250 u52-heat
run 1600x1250 u52-optimise
run 1600x1000 u52-machines
