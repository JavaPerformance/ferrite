#!/bin/bash
# U4.1's screenshots and browser checks, headless and isolated (HOME and the
# XDG dirs in a scratch folder; Chrome with a throwaway profile, no sound,
# inside `unshare -n`: no network). Shots go beside this folder.
#
# 1. The playable release page (D15): the studio's test makes a release of a
#    Minimal project with the real web port (ports/web/dist) and the Node
#    harness loads its game to the entry point; the release's web/ is kept,
#    and headless Chrome opens it from file:// (advice to run a local
#    server) and over the test's own local server (closed at the end):
#    a click on Play, the game reaches its entry point, every request to
#    the page's own origin.
# 2. The Release panel with its "Playable" option, on a small project.
# 3. D9: Video > Picture settings > Motion (the flicker warning; the rule
#    that keeps it off without display sync), and GPU read-backs of black
#    frame insertion and the rolling scan (the studio's motion test writes
#    them with FERRITE_U41_SHOTS).
#
# Needs: ports/web/build.sh run; the studio built into $T (cargo build).
# Usage: run-u41.sh [SCRATCH]
set -u
S=${1:-/tmp/claude-0/s/644348934172/scratchpad/u41/ux}
DOCS=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$DOCS/../../../.." && pwd)
T=${CARGO_TARGET_DIR:-$ROOT/target/agent-m8}
BIN=$T/debug/ferrite
mkdir -p "$S"

echo "== D15: the release, and its game in the Node harness"
(cd "$ROOT/crates/ferrite" && FERRITE_PLAY_RELEASE_OUT="$S/release-web" CARGO_TARGET_DIR=$T nice -n 10 \
  cargo test --offline --bins -j 8 release::web::tests::playable_page_reaches_its_entry_in_node -- --nocapture 2>&1 \
  | grep -E '^(ok|FAIL)|passed|test result|SKIPPED|^\{')
echo "== D15: the page in headless Chrome, offline"
(cd "$ROOT/ports/web" && timeout 180 unshare -n sh -c \
  "ip link set lo up && nice -n 10 node tests/release-browser.mjs '$S/release-web' '$S/browser' '$S/chrome-profile'")
for f in release-page-before release-page-playing play-page play-file-url; do
  [ -f "$S/browser/$f.png" ] && cp "$S/browser/$f.png" "$DOCS/u41-$f.png"
done

echo "== The Release panel's Playable option"
P=$S/proj/playdemo
rm -rf "$P" && mkdir -p "$P"
cat > "$P/ferrite-game.toml" <<TOML
name    = "playdemo"
title   = "Play demo"
model   = "48k"
source  = "main.asm"
formats = ["tap"]
entry   = "start"
TOML
cat > "$P/main.asm" <<ASM
; A border that cycles: a tiny program to release.
        org \$8000
start:  ei
main:   halt
        ld a,(count)
        inc a
        ld (count),a
        and 7
        out (\$fe),a
        jr main
count:  db 0
        end start
ASM
export HOME=$S/home XDG_CONFIG_HOME=$S/home/.config XDG_DATA_HOME=$S/home/.local/share
export XDG_CACHE_HOME=$S/home/.cache XDG_STATE_HOME=$S/home/.local/state
rm -rf "$S/home" "$S/out"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out"
(cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1080 --open-window project-run \
  --script "$DOCS/scripts/u41-release-play.txt" --script-out "$S/out" "$P" > "$S/u41-release-play.log" 2>&1)
grep -E 'script|ERROR|WARN' "$S/u41-release-play.log" | tail -8
if grep -q 'script_failures=0' "$S/u41-release-play.log"; then
  cp "$S"/out/*.png "$DOCS/"
else
  echo "u41-release-play failed: shots left in $S/out"
fi

echo "== D9: the Motion settings"
rm -rf "$S/home" "$S/out-motion"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out-motion"
# (Tall: the Picture settings menu runs below 1080 lines.)
(cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode studio --size 1920x1800 \
  --script "$DOCS/scripts/u41-motion-settings.txt" --script-out "$S/out-motion" > "$S/u41-motion-settings.log" 2>&1)
grep -E 'script|ERROR' "$S/u41-motion-settings.log" | tail -6
if grep -q 'script_failures=0' "$S/u41-motion-settings.log"; then
  cp "$S"/out-motion/*.png "$DOCS/"
else
  echo "u41-motion-settings failed: shots left in $S/out-motion"
fi
echo "== D9: BFI and rolling-scan refreshes read back from the GPU"
(cd "$ROOT/crates/ferrite" && FERRITE_U41_SHOTS="$DOCS" CARGO_TARGET_DIR=$T nice -n 10 \
  cargo test --offline --bins -j 8 video::motion::tests::gpu_follows_the_reference 2>&1 | grep -E 'test result')

echo "== D12: the bezels in play mode, and their GPU cost"
TAPE=$ROOT/ports/web/dist/games/glimmerwood.tzx
for style in none portable tv monitor; do
  for size in 1920x1080 3840x2160; do
    rm -rf "$S/home" "$S/out-bezel"
    mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out-bezel"
    cat > "$S/bezel.toml" <<TOML
[video]
filter = "crt"
[video.bezel]
style = "$style"
TOML
    (cd "$S" && timeout 600 nice -n 10 "$BIN" --headless --no-audio --ui-mode play --size $size --model 128k \
      --config "$S/bezel.toml" --script "$DOCS/scripts/u41-bezel.txt" --script-out "$S/out-bezel" "$TAPE" > "$S/u41-bezel.log" 2>&1)
    echo "$style $size: $(grep -o 'display_gpu_ms_avg=[0-9.]*\|script_failures=[0-9]*' "$S/u41-bezel.log" | tr '\n' ' ')"
    if [ "$size" = 1920x1080 ] && grep -q 'script_failures=0' "$S/u41-bezel.log"; then
      cp "$S/out-bezel/u41-bezel.png" "$DOCS/u41-bezel-$style.png"
    fi
  done
done
# The reflection shows on a coloured border: the colour bars, portable style.
rm -rf "$S/home" "$S/out-bezel"; mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$S/out-bezel"
printf '[video]\nfilter = "crt"\n[video.bezel]\nstyle = "portable"\nreflection = 1.0\nglare = 0.6\n' > "$S/bezel.toml"
(cd "$S" && timeout 300 nice -n 10 "$BIN" --headless --no-audio --ui-mode play --size 1920x1080 --pattern bars \
  --config "$S/bezel.toml" --script "$DOCS/scripts/u41-bezel.txt" --script-out "$S/out-bezel" > "$S/u41-bezel.log" 2>&1)
grep -q 'script_failures=0' "$S/u41-bezel.log" && cp "$S/out-bezel/u41-bezel.png" "$DOCS/u41-bezel-portable-bars.png"
