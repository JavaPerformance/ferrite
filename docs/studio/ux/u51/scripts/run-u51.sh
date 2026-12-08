#!/bin/bash
# Runs the U5.1 screenshot scripts headless and isolated (HOME and XDG_*
# under the scratch folder; no audio, no window). Usage: run-u51.sh [BINARY]
# Each run starts from a fresh scratch project (proj/) made from demo/:
# u51.zxa and sunset.png (original art, made by demo/make-demo.py) and the
# style sheet (12 KB for the file: it holds a screen).
S=${U51_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u51}
BIN=${1:-/root/thingy/ferrite/target/agent-u5-app/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
P=$S/proj/gfx
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/proj" && mkdir -p "$P"
cp "$D/../demo/u51.zxa" "$D/../demo/sunset.png" "$D/../demo/style.txt" "$P/"
printf '; U5.1 demo\n        org 32768\nstart:  ret\n' > "$S/proj/main.asm"
printf '# U5.1 screenshots.\nname   = "u51demo"\ntitle  = "U5.1 demo"\nmodel  = "48k"\nsource = "main.asm"\n' > "$S/proj/ferrite-game.toml"
cat > "$S/u51.toml" <<EOT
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
    --config "$S/u51.toml" --open-window "$win" --script "$D/$script.txt" --script-out "$OUT" "$S/proj" "$@" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1150 u51-sprite "anim:$P/u51.zxa"
run 1600x1000 u51-tiles "anim:$P/u51.zxa"
run 1600x1000 u51-font "anim:$P/u51.zxa"
run 1600x1000 u51-loading "anim:$P/u51.zxa"
run 1600x1000 u51-converter "anim:$P/u51.zxa"
