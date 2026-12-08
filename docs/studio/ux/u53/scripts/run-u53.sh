#!/bin/bash
# Runs the U5.3 screenshot scripts headless and isolated (HOME and XDG_*
# under the scratch folder; no audio, no window). Usage: run-u53.sh [BINARY]
# Each run starts from a fresh scratch project (proj/) with demo/u53.zxa
# (original art, made by demo/make-demo.py). U53_ONLY="u53-paths" runs some.
S=${U53_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u53}
BIN=${1:-/root/thingy/ferrite/target/agent-m8/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
P=$S/proj/gfx
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
rm -rf "$S/proj" && mkdir -p "$P"
python3 "$D/../demo/make-demo.py" "$P" >/dev/null
printf '; U5.3 demo\n        org 32768\nstart:  ret\n' > "$S/proj/main.asm"
printf '# U5.3 screenshots.\nname   = "u53demo"\ntitle  = "U5.3 demo"\nmodel  = "48k"\nsource = "main.asm"\n' > "$S/proj/ferrite-game.toml"
cat > "$S/u53.toml" <<EOT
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
run() { # size script [open-window...]
  local size=$1 script=$2; shift 2
  if [ -n "$U53_ONLY" ] && ! echo " $U53_ONLY " | grep -q " $script "; then return; fi
  echo "== $script ($size)"
  local wins=()
  for w in "$@"; do wins+=(--open-window "$w"); done
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/u53.toml" "${wins[@]}" --script "$D/$script.txt" --script-out "$OUT" "$S/proj" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
run 1600x1000 u53-keys "motion:$P/u53.zxa" motion-seq:kid_jump motion-key:arc:16 motion-at:16
run 1600x1000 u53-ease "motion:$P/u53.zxa" motion-seq:kid_attack motion-key:lunge:0 motion-at:4
run 1600x1000 u53-paths "motion:$P/u53.zxa" motion-view:paths motion-at:70
run 1600x1000 u53-frames "motion:$P/u53.zxa" motion-view:frames motion-seq:kid_walk motion-at:5
run 1600x1000 u53-rig "motion:$P/u53.zxa" motion-view:rig motion-at:6
run 1600x1000 u53-preview "motion:$P/u53.zxa" motion-seq:moth_fly motion-at:90
run 900x1000 u53-narrow "motion:$P/u53.zxa" motion-view:paths motion-at:40
