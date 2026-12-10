#!/usr/bin/env bash
# Assemble the native PGO binaries and check the ZIP on the same architecture.
set -euo pipefail
[[ $# == 3 && $(uname -s) == Darwin ]]
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
shared=$(cd "$1" && pwd)
export FERRITE_NATIVE_BIN_DIR
FERRITE_NATIVE_BIN_DIR=$(cd "$2" && pwd)
mkdir "$3"
out=$(cd "$3" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
arch=$(uname -m)
version=$(python3 -c 'import tomllib; print(tomllib.load(open("crates/ferrite/Cargo.toml","rb"))["package"]["version"])')
export FERRITE_DIST="$work/dist" FERRITE_HOST_ZXC="$FERRITE_NATIVE_BIN_DIR/zxc"
export FERRITE_PROGRAMMERS_GUIDE="$shared/documents/Programmers-Guide.html"
export FERRITE_PROGRAMMING_GUIDES="$shared/Programming-Guides"
export FERRITE_STUDIO_MANUAL="$shared/documents/Ferrite-Studio-Manual.pdf" FERRITE_WEB_PORT="$shared/web"

# The upstream universal library targets macOS 11. Ship the runner's slice.
curl --fail --location --retry 3 --output "$work/MoltenVK-macos.tar" \
    https://github.com/KhronosGroup/MoltenVK/releases/download/v1.4.1/MoltenVK-macos.tar
(cd "$work" && echo '5ea0c259df7ded9a275444820f09cced54d6e5a7c7a31d262de62a5cdb7e15cf  MoltenVK-macos.tar' | shasum -a 256 -c -)
tar -C "$work" -xf "$work/MoltenVK-macos.tar" MoltenVK/LICENSE MoltenVK/MoltenVK/dynamic/dylib/macOS/libMoltenVK.dylib
export MOLTENVK_DYLIB="$work/MoltenVK/MoltenVK/dynamic/dylib/macOS/libMoltenVK.dylib" MOLTENVK_LICENSE="$work/MoltenVK/LICENSE"
tools/package/macos.sh
archive="$FERRITE_DIST/Ferrite-$version-macos-$arch.zip"
ditto -x -k "$archive" "$work/extracted"
app="$work/extracted/Ferrite.app"
codesign --verify --deep --strict "$app"
resources="$app/Contents/Resources"
bin="$app/Contents/MacOS"
for file in Ferrite-Studio-Manual.pdf Programmers-Guide.html; do
    cmp "$resources/$file" "$shared/documents/$file"
done
for book in Ferrite-{C,BASIC,Game-Kit}-Guide.pdf; do
    cmp "$resources/Programming-Guides/$book" "$FERRITE_PROGRAMMING_GUIDES/$book"
done
plutil -lint "$app/Contents/Info.plist"
test "$("$bin/ferrite" --version)" = "ferrite $version"
cp -R "$resources/games" "$work/games"
for demo in demo demo-c demo-bas; do "$bin/zxc" build "$work/games/kit/$demo"; done
"$bin/ferrite" --no-audio --config "$work/studio.toml" --test-project "$work/games/showcase"
python3 tools/package/check-macos.py "$app" "$FERRITE_NATIVE_BIN_DIR" "$shared" "$out/macos-$arch-build-info.json"
install -m 644 "$archive" "$out/Ferrite-macOS-$arch.zip"
