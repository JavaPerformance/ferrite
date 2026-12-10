#!/usr/bin/env bash
# Full local release gate. Usage: tools/verify-all.sh [new or existing log directory]
set -u
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    echo "The full regression suite, including the 10,000-program fuzz test, runs locally." >&2
    exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
out=${1:-"$root/tmp/verify"}
mkdir -p "$out" || exit 1
out=$(cd "$out" && pwd) || exit 1
cd "$root" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$root/target/verify"}
export CARGO_INCREMENTAL=0
jobs=${FERRITE_VERIFY_JOBS:-8}
threads=(--test-threads "$jobs")
summary="$out/summary.txt"
: > "$summary" || exit 1
failed=0
gate() {
    local name=$1 limit=$2 code
    shift 2
    nice -n 10 timeout "$limit" "$@" > "$out/$name.log" 2>&1
    code=$?
    echo "$name exit $code" >> "$summary" || exit 1
    if ((code != 0)); then
        failed=1
        grep -m 5 -E '^test .* FAILED|^error(\[|:)' "$out/$name.log" >> "$summary"
    fi
    awk '/^test result:/ {p+=$4; f+=$6} END {if (NR && (p || f)) print "  "p" passed, "f" failed"}' "$out/$name.log" >> "$summary" || exit 1
}
for nx in 1 0; do
    gate "compilers-next$nx" 2400 env ZXC_NEXT="$nx" cargo test --locked -j "$jobs" \
        -p zxc -p zxc-ir -p zxc-z80 -p zxc-c -p zxc-basic -p zx-pack -p zxc-rt \
        -p zxc-contract -p zxc-debug -p zx-lang -p zx-lang-lsp -p zx-unit -- "${threads[@]}"
done
gate fuzz 2400 cargo test --release --locked -j "$jobs" -p zxc --test fuzz -- --include-ignored fuzz_10000 "${threads[@]}"
gate emulator 2400 cargo test --release --locked -j "$jobs" -p zx -p zx-tape -p zx-sweep -- "${threads[@]}"
gate games 3600 cargo test --release --locked -j "$jobs" -p ferrite-games --no-fail-fast -- "${threads[@]}"
gate studio-libs 2400 cargo test --release --locked -j "$jobs" -p zx-assets -p zx-gfx -p zx-music -p ferrite-ai \
    -p zx-crash -p zx-playreport -p zx-study -p zx-library --no-fail-fast -- "${threads[@]}"
gate studio 2400 cargo test --manifest-path crates/ferrite/Cargo.toml --locked --bins -j "$jobs" -- "${threads[@]}"
if cmp -s games/showcase/glimmerwood.tap games/showcase/build/glimmerwood.tap &&
   cmp -s games/showcase/glimmerwood.tzx games/showcase/build/glimmerwood.tzx; then
    echo "showcase release tapes identical" >> "$summary"
else
    echo "SHOWCASE RELEASE TAPES DIFFER" >> "$summary"
    failed=1
fi
cat "$summary" || exit 1
exit "$failed"
