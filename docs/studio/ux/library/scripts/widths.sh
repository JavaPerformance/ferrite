#!/bin/sh
# The Library pane's states at five pane widths (LIBRARY-UX.md "Proof",
# and the responsive check): 320, 400, 560, 800 and 1200 px. The pane is
# the bottom dock with the picture folded (the full height), the side
# docks folded to their rails, so the window is the width plus the two
# rails; everything runs headless, offline, with an isolated HOME and XDG
# dirs. No network is used.
#
#   sh widths.sh FERRITE FOLDERS CATALOGUE_CACHE OUT [WIDTHS]
#
# FERRITE          the ferrite binary
# FOLDERS          a folder of games (a scratch copy; only read)
# CATALOGUE_CACHE  a cache dir seeded with
#                  `cargo run -p zx-library --example zxdb_index -- ZIP DIR`
#                  (DIR is XDG_CACHE_HOME/ferrite/library)
# OUT              where the shots go (library-w<W>-<n>-<state>.png)
set -e
FERRITE=$1 FOLDERS=$2 CAT=$3 OUT=$4
WIDTHS=${5:-"320 400 560 800 1200"}
HERE=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir -p "$OUT"

conf() { # width, folders (empty: none)
    cat <<TOML
[ui.layout]
mode = "studio"
picture_folded = true
[ui.layout.left]
tabs = ["project"]
active = "project"
expanded = false
[ui.layout.right]
tabs = ["designer"]
active = "designer"
expanded = false
[ui.layout.bottom]
tabs = ["library", "output"]
active = "library"
size = 280.0
expanded = true
[library]
offline = true
TOML
    [ -n "$2" ] && echo "folders = [\"$2\"]"
    return 0
}

run() { # name, width, folders, cache dir to copy (or ""), script
    d=$T/$1-$2
    mkdir -p "$d/home" "$d/config" "$d/data" "$d/cache/ferrite"
    [ -n "$4" ] && cp -r "$4" "$d/cache/ferrite/library"
    conf "$2" "$3" > "$d/ferrite.toml"
    [ "$1" = progress ] && echo 'source = "catalogue"' >> "$d/ferrite.toml"
    sed "s/@W@/$2/g" "$5" > "$d/script.txt"
    if [ "$2" -lt 360 ]; then
        sed -i 's/^#tiny //; /^#notiny /d' "$d/script.txt"
    else
        sed -i 's/^#notiny //' "$d/script.txt"
    fi
    if [ "$2" -lt 900 ]; then
        sed -i 's/^#narrow //' "$d/script.txt"
    else
        sed -i 's/^#wide //' "$d/script.txt"
    fi
    HOME=$d/home XDG_CONFIG_HOME=$d/config XDG_DATA_HOME=$d/data XDG_CACHE_HOME=$d/cache \
        "$FERRITE" --headless --no-audio --ui-mode studio --size "$(($2 + 62))x900" \
        --config "$d/ferrite.toml" --script "$d/script.txt" --script-out "$OUT" > "$d/log.txt" 2>&1 \
        || { echo "$1 at $2 failed:"; tail -20 "$d/log.txt"; }
    grep -i "\.bad\|invalid config" "$d/log.txt" || true
    grep "matched to the catalogue" "$d/log.txt" || true
}

for w in $WIDTHS; do
    run first-run "$w" "" "" "$HERE/widths-first-run.txt"
    run before "$w" "$FOLDERS" "" "$HERE/widths-before-catalogue.txt"
    run states "$w" "$FOLDERS" "$CAT" "$HERE/widths-states.txt"
    # With COVER_CACHE (the catalogue cache plus a made-up cover for
    # entry 0009338 under files/zxdb/sinclair/entries/0009338/), the cover
    # shots too.
    [ -n "$COVER_CACHE" ] && run cover "$w" "$FOLDERS" "$COVER_CACHE" "$HERE/widths-cover.txt"
    # With PROGRESS_CACHE (a cache holding only zxdb/ZXDB_mysql.sql.zip),
    # the catalogue being opened and indexed.
    [ -n "$PROGRESS_CACHE" ] && run progress "$w" "$FOLDERS" "$PROGRESS_CACHE" "$HERE/widths-progress.txt"
done
