#!/bin/bash
# Runs the play-mode menu scripts headless, isolated (env.sh), at a
# windowed and a full-screen size. Usage: run-menus.sh [BINARY]
cd /tmp/claude-0/s/644348934172/scratchpad/u1 || exit 1
. ./env.sh
BIN=${1:-/root/thingy/ferrite/target/agent-u1/debug/ferrite}
for sz in 1280x800 1920x1080; do
  for t in menu-mouse menu-submenu menu-keys menu-rclick; do
    echo "== $sz $t"
    timeout 300 nice -n 10 "$BIN" --headless --no-audio --ui-mode play --size $sz \
      --config "$PWD/none.toml" --script "scripts/$t.txt" --script-out "$PWD/menu/$sz" 2>&1 \
      | grep -E 'script|^line' | tail -6
  done
done
echo "== 1280x800 menu-rclick-mouse (Kempston mouse on)"
timeout 300 nice -n 10 "$BIN" --headless --no-audio --ui-mode play --size 1280x800 \
  --config "$PWD/kmouse.toml" --script scripts/menu-rclick-mouse.txt --script-out "$PWD/menu" 2>&1 \
  | grep -E 'script|^line' | tail -6
