#!/bin/bash
# The full check run after each wave of work (see docs/HANDOVER.md).
# Runs every compiler crate with the zxc speed-ups on and off, the
# 10,000-program fuzz test, the emulator, every game, the studio's
# libraries (assets, graphics, music, AI, crash, play report, study), the studio, and
# checks that Glimmerwood's release tapes are byte-identical.
#
# Usage: tools/verify-all.sh [OUTDIR]
# Uses -j 8 and 8 test threads at nice 10 (one "heavy" slot). It takes
# about 20-30 minutes. A summary is written to OUTDIR/summary.txt.
cd "$(dirname "$0")/.." || exit 1
ROOT=$(pwd)
O=${1:-$ROOT/tmp/verify}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target/verify}
rm -rf "$O"; mkdir -p "$O"
J="-j 8"; T="--test-threads 8"
for nx in 1 0; do
  ZXC_NEXT=$nx nice -n 10 timeout 2400 cargo test $J -p zxc -p zxc-ir -p zxc-z80 -p zxc-c -p zxc-basic \
    -p zx-pack -p zxc-rt -p zxc-contract -p zxc-debug -p zx-lang -p zx-lang-lsp -p zx-unit -- $T \
    > "$O/compilers-next$nx.log" 2>&1
  echo "compilers ZXC_NEXT=$nx exit $?" >> "$O/summary.txt"
done
nice -n 10 timeout 2400 cargo test --release $J -p zxc --test fuzz -- --include-ignored fuzz_10000 $T \
  > "$O/fuzz.log" 2>&1; echo "fuzz_10000 exit $?" >> "$O/summary.txt"
nice -n 10 timeout 2400 cargo test --release $J -p zx -p zx-tape -p zx-sweep -- $T \
  > "$O/emulator.log" 2>&1; echo "emulator exit $?" >> "$O/summary.txt"
nice -n 10 timeout 3600 cargo test --release $J -p ferrite-games --no-fail-fast -- $T \
  > "$O/games.log" 2>&1; echo "ferrite-games exit $?" >> "$O/summary.txt"
nice -n 10 timeout 2400 cargo test --release $J -p zx-assets -p zx-gfx -p zx-music -p ferrite-ai -p zx-crash \
  -p zx-playreport -p zx-study -- $T > "$O/studio-libs.log" 2>&1; echo "studio libraries exit $?" >> "$O/summary.txt"
# The studio is its own workspace (excluded from the root one) and a binary only.
(cd crates/ferrite && nice -n 10 timeout 2400 cargo test --bins $J -- $T > "$O/studio.log" 2>&1
 echo "studio exit $?" >> "$O/summary.txt")
if cmp -s games/showcase/glimmerwood.tap games/showcase/build/glimmerwood.tap \
   && cmp -s games/showcase/glimmerwood.tzx games/showcase/build/glimmerwood.tzx; then
  echo "showcase release tapes identical" >> "$O/summary.txt"
else
  echo "SHOWCASE RELEASE TAPES DIFFER: stop and investigate" >> "$O/summary.txt"
fi
for f in "$O"/*.log; do
  echo "$(basename "$f"): $(grep -E '^test result' "$f" | awk '{p+=$4; fl+=$6} END {print p" passed, "fl" failed"}')" >> "$O/summary.txt"
  grep -E '^test .* FAILED|^error(\[|:)' "$f" | head -5 >> "$O/summary.txt"
done
rm -rf "$CARGO_TARGET_DIR"/debug/incremental "$CARGO_TARGET_DIR"/release/incremental
cat "$O/summary.txt"
