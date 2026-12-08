#!/bin/bash
# Runs S1's UI scripts (the Statistics tab's Investigate page: slow
# updates replayed, replay profiling and A/B compare, the game loop, the
# model matrix, the report) headless and isolated (HOME and the XDG dirs
# in a scratch folder), on copies (the real games/ are not touched):
# Glimmerwood (games/showcase, copied without its build/, and the Kit
# beside it) and a small
# assembly program with no Kit, slowloop, written here twice: A as is and
# B with one more routine called every update (the A/B's known change;
# --open-window perf-b=PROJECT builds B and runs it when Compare is
# pressed, named by its own symbols); and a third, tearing, that fills the
# screen by LDIR as the beam draws it, for the beam race marks in the
# frame timeline. The screenshots go beside this folder.
# Usage: run-s1.sh [BINARY] [SCRATCH] [SCRIPT...]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/s1/ux}
shift 2 2>/dev/null
DOCS=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$DOCS/../../../.." && pwd)
slowloop() { # DIR EXTRA
  mkdir -p "$1"
  cat > "$1/ferrite-game.toml" <<TOML
name    = "slowloop"
title   = "Slow loop"
model   = "48k"
source  = "main.asm"
formats = ["tap"]
entry   = "start"
TOML
  cat > "$1/main.asm" <<ASM
; A HALT loop with no Game Kit: an update a frame, every 8th one heavy
; (it takes two frames).
        org \$8000
start:  ei
main:   halt
        call update
        jr main

update: ld hl,count
        inc (hl)
        ld a,(hl)
        and 7
        jr nz,light
        call heavy
light:  call draw
$2
        ret

draw:   ld hl,\$4000
        ld a,(count)
        ld b,64
.d1:    ld (hl),a
        inc hl
        djnz .d1
        ret

heavy:  ld bc,3000
.h1:    dec bc
        ld a,b
        or c
        jr nz,.h1
        ret

extra:  ld b,200
.e1:    djnz .e1
        ret

count:  db 0
        end start
ASM
}
if [ ! -d "$S/proj/glimmerwood" ]; then
  mkdir -p "$S/proj"
  cp -r "$ROOT/games/showcase" "$S/proj/glimmerwood" && rm -rf "$S/proj/glimmerwood/build" "$S/proj/glimmerwood/tests"
  # (Its manifest's Kit path is ../kit.)
  cp -r "$ROOT/games/kit" "$S/proj/kit"
  # A screen filled with LDIR while the beam draws it: beam races.
  mkdir -p "$S/proj/tearing"
  cat > "$S/proj/tearing/ferrite-game.toml" <<TOML
name    = "tearing"
title   = "Tearing"
model   = "48k"
source  = "main.asm"
formats = ["tap"]
entry   = "start"
TOML
  cat > "$S/proj/tearing/main.asm" <<ASM
; Each update fills the pixels with the next value by LDIR (about 1.8
; frames), so its writes meet the beam: beam races.
        org \$8000
start:  ei
main:   halt
        ld hl,count
        inc (hl)
        ld a,(hl)
        ld hl,\$4000
        ld de,\$4001
        ld (hl),a
        ld bc,6143
        ldir
        jr main
count:  db 0
        end start
ASM
  slowloop "$S/proj/slowloop" ""
  slowloop "$S/proj/slowloop-b" "        call extra"
fi
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
run() {
  local script=$1 game=$2 extra=$3
  echo "== $script $game"
  rm -rf "$S/home" "$S/out/$script" "$S/proj/$game/build" "$S/proj/$game/perf-report"
  mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out"
  (cd "$S" && timeout 900 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 $extra \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$script" "$S/proj/$game" > "$S/$script.log" 2>&1)
  grep -E 'script|ERROR|WARN|\.bad' "$S/$script.log" | tail -12
  # Only a clean run's shots replace the ones here.
  if grep -q 'script_failures=0' "$S/$script.log"; then
    cp "$S"/out/$script/*.png "$DOCS/"
  else
    echo "$script failed: shots left in $S/out/$script"
  fi
}
for s in ${@:-s1-glimmerwood s1-ab s1-races}; do
  case $s in
    s1-glimmerwood) run s1-glimmerwood glimmerwood "--open-window project-run" ;;
    s1-races) run s1-races tearing "--open-window project-run --open-window timeline-pick" ;;
    # (B, the changed copy, is built by the run: --open-window perf-b.)
    s1-ab) run s1-ab slowloop "--open-window project-run --open-window perf-b=$S/proj/slowloop-b" ;;
  esac
done
