#!/usr/bin/env bash
# Windows release, cross-compiled with MinGW: dist/ferrite-VERSION-windows-x86_64.zip
# Needs: rustup's stable toolchain with the x86_64-pc-windows-gnu target and
# x86_64-w64-mingw32-gcc. Vulkan comes with the GPU driver on Windows.
source "$(dirname "$0")/common.sh"
TARGET=x86_64-pc-windows-gnu
STAGE="$(mktemp -d "$DIST/.windows-XXXXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
version_num=${VERSION%%[-+]*}
flags=0
if [[ "$VERSION" == *-* ]]; then flags=VS_FF_PRERELEASE; fi
cat > "$STAGE/ferrite-version.h" <<HEADER
#define FERRITE_VERSION_NUM ${version_num//./,},0
#define FERRITE_VERSION_STR "$VERSION"
#define FERRITE_FILE_FLAGS $flags
HEADER
x86_64-w64-mingw32-windres -I "$STAGE" -I "$ROOT/tools/package/assets" \
    -i "$ROOT/tools/package/assets/ferrite.rc" -O coff -o "$STAGE/version.o"
resource_dir="$CARGO_TARGET_DIR/$TARGET/ferrite-resources"
mkdir -p "$resource_dir"
resource_id=$(sha256sum "$STAGE/version.o" | cut -d' ' -f1)
FERRITE_WINDOWS_RESOURCE="$resource_dir/$resource_id.o"
cp "$STAGE/version.o" "$FERRITE_WINDOWS_RESOURCE"
build_package "$TARGET" "$@"
PKG="$STAGE/ferrite-$VERSION-windows-x86_64"
mkdir -p "$PKG"
install_tools "$PKG" "$CARGO_TARGET_DIR/$TARGET/release" ".exe" x86_64-w64-mingw32-strip
install_resources "$PKG"
cp "$ROOT/tools/package/assets/ferrite.ico" "$PKG/"
cp "$ROOT/tools/package/windows-smoke.ps1" "$PKG/"
notices "$PKG" "$TARGET"
cat > "$PKG/README-WINDOWS.txt" <<'TXT'
Ferrite for Windows

Run ferrite.exe. Vulkan is provided by your graphics driver (NVIDIA, AMD and
Intel drivers include it); if Ferrite reports that Vulkan is missing, update
the graphics driver. Drag tapes, snapshots or disks onto the window to load
them, or use File > Open. From PowerShell in the extracted folder, run
.\windows-smoke.ps1 -Desktop to build the examples and test rendering.
It saves screenshots and logs in a new temporary folder.
TXT
(cd "$STAGE" && python3 -c "import shutil,sys; shutil.make_archive(sys.argv[1], 'zip', '.', sys.argv[2])" \
    "$STAGE/ferrite-$VERSION-windows-x86_64" "ferrite-$VERSION-windows-x86_64")
ln "$STAGE/ferrite-$VERSION-windows-x86_64.zip" "$DIST/ferrite-$VERSION-windows-x86_64.zip"
rm -rf "$STAGE"
echo "wrote $DIST/ferrite-$VERSION-windows-x86_64.zip"
