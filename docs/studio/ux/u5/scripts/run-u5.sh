#!/bin/bash
# Runs the U5.0 screenshot scripts headless and isolated (HOME and XDG_*
# under the scratch folder; no audio, no window). Usage: run-u5.sh [BINARY]
# Each run starts from a fresh scratch project (proj/): Swarm's
# swarm.anim, the hero demo, a style sheet with budgets and a main.asm
# that prints a title (demo/), and its config (u5.toml).
S=${U5_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u5}
BIN=${1:-/root/thingy/ferrite/target/agent-u5-app/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
P=$S/proj/gfx
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/proj" && mkdir -p "$P"
cp "$D/../../../../../games/swarm/gfx/swarm.anim" "$D/../demo/hero.zxa" "$D/../demo/style.txt" "$P/"
cp "$D/../demo/main.asm" "$S/proj/"
printf '# U5.0 screenshots: Swarm'"'"'s sprites and the hero demo.\nname   = "u5demo"\ntitle  = "U5 demo"\nmodel  = "48k"\nsource = "main.asm"\n' > "$S/proj/ferrite-game.toml"
cat > "$S/u5.toml" <<EOT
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
run() { # size script open-window [extra...]
  local size=$1 script=$2 win=$3; shift 3
  echo "== $script ($size)"
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/u5.toml" --open-window "$win" --script "$D/$script.txt" --script-out "$OUT" "$S/proj" "$@" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1000 u5-animation "anim:$P/swarm.anim"
run 1600x1000 u5-compare "anim:$P/hero.zxa"
run 1600x1000 u5-clash "anim:$P/hero.zxa"
run 1600x1000 u5-costbar "anim:$P/swarm.anim"
run 1600x1000 u5-empty anim
run 720x900 u5-narrow "anim:$P/swarm.anim"
# The grab reads the machine's screen: the project's main.asm prints a
# title in colour (project-run builds it and runs its tape).
run 1600x1000 u5-grab "anim:$P/hero.zxa" --open-window project-run
echo "== u5-200 (200 %)"
cp "$D/u5-animation.txt" "$S/u5-200.txt" && sed -i 's/shot u5-animation window/shot u5-200 window half/' "$S/u5-200.txt"
timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size 3200x2000 --ui-scale 2 \
  --config "$S/u5.toml" --open-window "anim:$P/swarm.anim" --script "$S/u5-200.txt" --script-out "$OUT" "$S/proj" 2>&1 \
  | grep -E 'script|^line|error' | tail -6
