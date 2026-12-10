#!/usr/bin/env bash
# Train a local LLVM profile or build the Linux x86-64-v2 Studio with one.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
target=x86_64-unknown-linux-gnu
export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
llvm_feature=llvm-static
if [[ ${1:-} == --system-llvm ]]; then
    llvm_feature=llvm
    shift
fi
if [[ $# == 2 && $1 == --train ]]; then
    profdata=${LLVM_PROFDATA:-llvm-profdata}
    rust_llvm=$(rustc -vV | sed -n 's/^LLVM version: \([0-9]*\).*/\1/p')
    tool_llvm=$("$profdata" --version | sed -n 's/.*LLVM version \([0-9]*\).*/\1/p')
    if [[ -z "$rust_llvm" || "$rust_llvm" != "$tool_llvm" ]]; then
        echo "Set LLVM_PROFDATA to the llvm-profdata matching rustc's LLVM $rust_llvm." >&2
        exit 1
    fi
    mkdir -p "$(dirname "$2")"
    mkdir -m 700 "$2"
    run=$(cd "$2" && pwd)
    mkdir -p "$run"/{raw,games,config,data,cache,runtime}
    chmod 700 "$run/runtime"
    export XDG_CONFIG_HOME="$run/config" XDG_DATA_HOME="$run/data"
    export XDG_CACHE_HOME="$run/cache" XDG_RUNTIME_DIR="$run/runtime"
    cp -R "$root"/games/{kit,showcase,saltglass,tideway} "$run/games/"
    export CARGO_TARGET_DIR="${FERRITE_TRAIN_TARGET:-$root/target/agent-pgo-gen}"
    mkdir -p "$CARGO_TARGET_DIR"
    CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd)
    cd "$root/crates/ferrite"
    CARGO_ENCODED_RUSTFLAGS=$'-Ctarget-cpu=x86-64-v2\x1f'"-Cprofile-generate=$run/raw" \
        nice -n 10 cargo build --locked --release --features "$llvm_feature" --target "$target" -j "${CARGO_BUILD_JOBS:-4}"
    binary="$CARGO_TARGET_DIR/$target/release/ferrite"
    export LLVM_PROFILE_FILE="$run/raw/%m-%p.profraw"
    "$binary" --test-llvm
    cd "$run"
    for game in tideway saltglass showcase; do
        nice -n 10 "$binary" --no-audio --playtest "games/$game" --runs 2 --minutes 1 \
            --machines 48k,128k --threads 4 --out "$run/training-$game"
    done
    for filter in sharp pal crt; do
        for model in 48k 128k; do
            nice -n 10 "$binary" --no-audio --headless --test-ui --model "$model" --filter "$filter" \
                --frames 1500 --size 1600x1000 --screenshot "$run/$filter-$model.png" games/showcase/glimmerwood.tap
        done
    done
    nice -n 10 "$binary" --no-audio --test-project games/showcase
    "$profdata" merge -o "$run/merged.profdata" "$run/raw"
    echo "Trained $run/merged.profdata"
    exit 0
fi
if [[ $# != 1 || ! -s "$1" ]]; then
    echo "Usage: tools/package/linux-pgo.sh [--system-llvm] {--train NEW_DIRECTORY | FILE.profdata}" >&2
    exit 2
fi
profile=$(realpath "$1")
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target/agent-fast}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd)
export CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=symbols
export CARGO_ENCODED_RUSTFLAGS=$'-Ctarget-cpu=x86-64-v2\x1f'"-Cprofile-use=$profile"
small=(rmcp h2 hyper hyper-util tokio rustls ring reqwest ureq http serde_json
    toml toml_edit clap_builder skrifa read-fonts ttf-parser vello_cpu
    fearless_simd tiny-skia dbus x11rb-protocol smithay-client-toolkit
    wayland-client wayland-protocols wayland-backend png jpeg-decoder miniz_oxide
    ferrite-ai zx-study zx-playreport zx-crash zx-library zx-history zx-lang
    zx-unit zxc-contract zxc-debug ferrite-games)
config=()
for crate in "${small[@]}"; do
    config+=(--config "profile.release.package.\"$crate\".opt-level=\"s\"")
done
cd "$root/crates/ferrite"
nice -n 10 cargo build --release --locked --features "$llvm_feature" --target "$target" -j "${CARGO_BUILD_JOBS:-4}" "${config[@]}"
"$CARGO_TARGET_DIR/$target/release/ferrite" --test-llvm
echo "Built $CARGO_TARGET_DIR/$target/release/ferrite"
