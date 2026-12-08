#!/bin/bash
# Runs S7's screenshots (the Study panel, docs/studio/S7.md) headless and
# isolated: HOME and the XDG dirs point into a scratch folder, so the
# studies go to the scratch data folder, never the user's. Only our own
# game is studied: a copy of games/showcase/glimmerwood.tap.
#   1. `ferrite --study` makes a study from a robot-played session;
#   2. a name and a comment go in its side file (notes.json) and the
#      saved session is studied again (the notes are kept);
#   3. UI scripts shoot the panel's tabs, and a live session studied
#      from the panel ("Study this session").
# The screenshots go beside this folder.
# Usage: run-s7.sh [BINARY] [SCRATCH] [SCRIPT...]
BIN=${1:-/root/thingy/ferrite/target/agent-m3/debug/ferrite}
S=${2:-/tmp/claude-0/s/644348934172/scratchpad/s7/ux}
shift 2 2>/dev/null
DOCS=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$DOCS/../../../.." && pwd)
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
STUDY=$XDG_DATA_HOME/ferrite/studies/glimmerwood
rm -rf "$S/home" "$S/out" && mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out"
cp "$ROOT/games/showcase/glimmerwood.tap" "$S/glimmerwood.tap"
echo "== study (robot session)"
nice -n 10 "$BIN" --study "$S/glimmerwood.tap" --study-seconds 150 --study-policy joystick > "$S/study.log" 2>&1 || { cat "$S/study.log"; exit 1; }
cat "$S/study.log"
# The user's notes: name the routine that takes a life, comment the line.
python3 - "$STUDY" <<'PY'
import json, sys
d = sys.argv[1]
labels = json.load(open(d + "/labels.json"))
subs = sorted(l["addr"] for l in labels if l["kind"] == "Sub" and l["addr"] <= 0x9761)
notes = {"labels": {"%04X" % subs[-1]: "lose_life"}, "comments": {"9761": "a life is lost here: the cheat finder NOPs this DEC (HL)"}}
json.dump(notes, open(d + "/notes.json", "w"), indent=1)
print("lose_life = $%04X" % subs[-1])
PY
echo "== re-analysis with the notes"
nice -n 10 "$BIN" --study "$S/glimmerwood.tap" --session "$STUDY/session.fzr" > "$S/study2.log" 2>&1 || { cat "$S/study2.log"; exit 1; }
grep -E 'reassembly|labels' "$S/study2.log"
grep -c 'lose_life' "$STUDY/listing.asm"
run() {
  local script=$1 window=$2 extra=$3
  echo "== $script"
  rm -rf "$S/out/$script"
  (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 --open-window "$window" $extra \
    --script "$DOCS/scripts/$script.txt" --script-out "$S/out/$script" > "$S/$script.log" 2>&1)
  grep -E 'script|ERROR|WARN|\.bad' "$S/$script.log" | tail -8
  if grep -q 'script_failures=0' "$S/$script.log"; then
    cp "$S"/out/$script/*.png "$DOCS/"
  else
    echo "$script failed: shots left in $S/out/$script"
  fi
}
for s in ${@:-s7-overview s7-listing s7-hot s7-cheats s7-live}; do
  case $s in
    s7-overview) run s7-overview study:overview ;;
    s7-listing) run s7-listing study:listing,select=9761 ;;
    s7-hot) run s7-hot study:hot ;;
    s7-cheats) run s7-cheats study:cheats ;;
    s7-live) run s7-live study "$S/glimmerwood.tap" ;;
  esac
done
