#!/bin/sh
# cargo check for aarch64-apple-darwin on Linux: ring (rustls) compiles C, so
# give cc-rs clang plus minimal stand-ins for the two SDK headers it needs.
export CC_aarch64_apple_darwin=clang AR_aarch64_apple_darwin=llvm-ar
export CFLAGS_aarch64_apple_darwin="-I/tmp/claude-0/-root-thingy/85e16ab9-85cc-4a68-a00d-4fb242db2caf/scratchpad/macos-inc -ffreestanding"
exec ~/.cargo/bin/rustup run stable cargo check --target aarch64-apple-darwin "$@"
