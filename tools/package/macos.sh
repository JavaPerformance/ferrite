#!/usr/bin/env bash
# macOS release: dist/Ferrite-VERSION-macos.zip containing Ferrite.app.
# Run on macOS with Xcode command line tools.
# Vulkan on macOS is MoltenVK: install the LunarG Vulkan SDK
# (https://vulkan.lunarg.com/sdk/home#mac) and set VULKAN_SDK, or point
# MOLTENVK_DYLIB at a libMoltenVK.dylib; it is bundled into the app.
source "$(dirname "$0")/common.sh"
ARCH="$(uname -m)"
build_package "" "$@"
MVK="${MOLTENVK_DYLIB:-${VULKAN_SDK:-}/lib/libMoltenVK.dylib}"
[ -f "$MVK" ] || { echo "libMoltenVK.dylib not found (set VULKAN_SDK or MOLTENVK_DYLIB)"; exit 1; }
STAGE="$(mktemp -d "$DIST/.macos-XXXXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
APPDIR="$STAGE/Ferrite.app/Contents"
mkdir -p "$APPDIR/MacOS" "$APPDIR/Resources/vulkan/icd.d" "$APPDIR/Frameworks"
install_tools "$APPDIR/MacOS" "$CARGO_TARGET_DIR/release" "" strip
install_resources "$APPDIR/Resources"
lipo "$MVK" -verify_arch "$ARCH"
if [[ "$(lipo -archs "$MVK")" == "$ARCH" ]]; then
    cp "$MVK" "$APPDIR/Frameworks/libMoltenVK.dylib"
else
    lipo "$MVK" -thin "$ARCH" -output "$APPDIR/Frameworks/libMoltenVK.dylib"
fi
if [[ -n "${MOLTENVK_LICENSE:-}" ]]; then
    install -m 644 "$MOLTENVK_LICENSE" "$APPDIR/Resources/MoltenVK-LICENSE.txt"
fi
cat > "$APPDIR/Resources/vulkan/icd.d/MoltenVK_icd.json" <<'JSON'
{ "file_format_version": "1.0.0",
  "ICD": { "library_path": "../../../Frameworks/libMoltenVK.dylib", "api_version": "1.2.0", "is_portability_driver": true } }
JSON
ICONSET="$STAGE/ferrite.iconset"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
    cp "$ROOT/tools/package/assets/ferrite-$s.png" "$ICONSET/icon_${s}x${s}.png"
done
for s in 16 32 128 256 512; do
    cp "$ROOT/tools/package/assets/ferrite-$((s * 2)).png" "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$APPDIR/Resources/ferrite.icns"
# Bundle version fields use numeric release components. Keep the semver label
# in the user-facing information and the archive filename.
bundle_version=${VERSION%%[-+]*}
cat > "$APPDIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Ferrite</string>
  <key>CFBundleIdentifier</key><string>org.ferrite.emulator</string>
  <key>CFBundleVersion</key><string>$bundle_version</string>
  <key>CFBundleShortVersionString</key><string>$bundle_version</string>
  <key>CFBundleGetInfoString</key><string>Ferrite Studio $VERSION</string>
  <key>CFBundleExecutable</key><string>ferrite</string>
  <key>CFBundleIconFile</key><string>ferrite</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSEnvironment</key><dict>
    <key>VK_ICD_FILENAMES</key><string>@executable_path/../Resources/vulkan/icd.d/MoltenVK_icd.json</string>
  </dict>
</dict></plist>
PLIST
notices "$APPDIR/Resources"
codesign --force --deep --sign - "$STAGE/Ferrite.app"
codesign --verify --deep --strict "$STAGE/Ferrite.app"
"$APPDIR/MacOS/ferrite" --test-llvm
(cd "$STAGE" && ditto -c -k --keepParent Ferrite.app "$STAGE/Ferrite-$VERSION-macos-$ARCH.zip")
ln "$STAGE/Ferrite-$VERSION-macos-$ARCH.zip" "$DIST/Ferrite-$VERSION-macos-$ARCH.zip"
rm -rf "$STAGE"
echo "wrote $DIST/Ferrite-$VERSION-macos-$ARCH.zip"
