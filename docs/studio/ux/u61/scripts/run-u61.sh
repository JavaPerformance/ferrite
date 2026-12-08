#!/bin/bash
# Runs the U6.1 (music studio core) screenshot scripts headless and
# isolated: HOME and XDG_* under the scratch folder, --no-audio, no window.
# All playback is rendered to buffers (the Machines and Scopes tabs run the
# song on emulated machines); nothing reaches the speakers.
# Usage: run-u61.sh [BINARY]. U61_ONLY="u61-roll u61-piano" runs some.
S=${U61_SCRATCH:-/tmp/claude-0/s/644348934172/scratchpad/u61}
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
D=$(cd "$(dirname "$0")" && pwd)
OUT=$D/..
mkdir -p "$S/home" "$S/config" "$S/data" "$S/cache"
export HOME=$S/home XDG_CONFIG_HOME=$S/config XDG_DATA_HOME=$S/data XDG_CACHE_HOME=$S/cache
cat > "$S/u61.toml" <<EOT
[ui.layout]
mode = "studio"

[ui.layout.left]
tabs = ["project"]
active = "project"
size = 260.0
expanded = false

[ui.layout.bottom]
tabs = ["music"]
active = "music"
size = 900.0
expanded = true
EOT
run() { # size script open-window...
  local size=$1 script=$2; shift 2
  [ -n "$U61_ONLY" ] && [[ " $U61_ONLY " != *" $script "* ]] && return
  echo "== $script ($size)"
  local wins=()
  for w in "$@"; do wins+=(--open-window "$w"); done
  timeout 300 nice -n 10 "$BIN" --headless --no-audio --test-ui --ui-mode studio --size "$size" \
    --config "$S/u61.toml" "${wins[@]}" --script "$D/$script.txt" --script-out "$OUT" 2>&1 \
    | grep -E 'script|^line|error' | tail -6
}
# One song, two views: the same note drawn in the piano roll (channel B,
# row 6, G-4) shows in the tracker's cells.
run 1600x1100 u61-tracker music:edit-demo music:tracker
run 1600x1100 u61-roll music:edit-demo music:roll
# The piano: tuning per clock (128K; an AY on a 48K at a user-set 2 MHz),
# with the Pro Tracker key map's keys on the keys.
run 1600x1100 u61-piano music:piano music:clock:128k music:keys:protracker
run 1600x1100 u61-piano-48k music:piano music:clock:48k=2.0 music:keys:musical
# A/B and meters: 128K AY against the 48K beeper version; TurboSound
# against the Pentagon.
run 1600x1100 u61-machines music:machines music:ab:128k,beeper
run 1600x1100 u61-machines-ts music:machines music:ab:ts,pentagon
# Scopes, spectrum, spectrogram, registers and envelope at frame 300.
run 1600x1100 u61-scopes music:scopes music:ab:128k,pentagon music:frame:300
