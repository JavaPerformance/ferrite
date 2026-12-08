#!/bin/bash
# Runs the U3 UI scripts headless, isolated (env.sh: HOME and XDG dirs in
# the scratchpad, so ~/ferrite-games is a fresh one), and writes the
# screenshots beside this folder. Usage: run-u3.sh [BINARY]
S=/tmp/claude-0/s/644348934172/scratchpad/u3
cd "$S" || exit 1
. ./env.sh
BIN=${1:-/root/thingy/ferrite/target/agent-u1/debug/ferrite}
DOCS=/root/thingy/ferrite/docs/studio/ux/u3
run() {
  local name=$1; shift
  echo "== $name"
  local config=$S/none.toml
  if [ "$1" = "--config" ]; then config=$2; shift 2; fi
  timeout 600 nice -n 10 "$BIN" --headless --no-audio --size 1280x800 --config "$config" "$@" \
    --script "$DOCS/scripts/$name.txt" --script-out "$DOCS" 2>&1 | grep -E 'script|^line|error' | tail -8
}
rm -rf "$S/home/ferrite-games"
run u3-1-first-launch --ui-mode play --open-window start
run u3-2-lesson --ui-mode studio --open-window start
printf '[ui.layout.bottom]\nsize = 470.0\n' > "$S/tall-bottom.toml"
run u3-3-three-ways --config "$S/tall-bottom.toml" --ui-mode studio
run u3-4-settings --ui-mode studio
run u3-5-languages --ui-mode studio --open-window start
