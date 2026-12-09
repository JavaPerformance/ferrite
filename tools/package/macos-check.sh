#!/usr/bin/env bash
# Type-check the complete desktop target using an installed macOS SDK.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
sdk=${SDKROOT:-}
if [[ -z "$sdk" ]] && command -v xcrun >/dev/null; then
    sdk=$(xcrun --sdk macosx --show-sdk-path)
fi
if [[ -z "$sdk" || ! -f "$sdk/usr/include/stdio.h" ]]; then
    echo 'A macOS SDK is required. Set SDKROOT to MacOSX.sdk, or run this check on a Mac with Xcode command-line tools.' >&2
    exit 1
fi
export SDKROOT="$sdk"
export CC_aarch64_apple_darwin=${CC_aarch64_apple_darwin:-clang}
if command -v xcrun >/dev/null; then
    export AR_aarch64_apple_darwin=${AR_aarch64_apple_darwin:-$(xcrun --find ar)}
else
    export AR_aarch64_apple_darwin=${AR_aarch64_apple_darwin:-llvm-ar}
fi
exec cargo +stable check --manifest-path "$root/crates/ferrite/Cargo.toml" --locked --target aarch64-apple-darwin "$@"
