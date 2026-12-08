#!/usr/bin/env bash
# macOS release: dist/Ferrite-VERSION-macos.zip containing Ferrite.app.
# RUN THIS ON A MAC (needs Xcode command line tools). Untested so far.
# Vulkan on macOS is MoltenVK: install the LunarG Vulkan SDK
# (https://vulkan.lunarg.com/sdk/home#mac) and set VULKAN_SDK, or point
# MOLTENVK_DYLIB at a libMoltenVK.dylib; it is bundled into the app.
source "$(dirname "$0")/common.sh"
ARCH="$(uname -m)"
(cd "$APP" && cargo build --release "$@")
MVK="${MOLTENVK_DYLIB:-${VULKAN_SDK:-}/lib/libMoltenVK.dylib}"
[ -f "$MVK" ] || { echo "libMoltenVK.dylib not found (set VULKAN_SDK or MOLTENVK_DYLIB)"; exit 1; }
STAGE="$(mktemp -d)"
APPDIR="$STAGE/Ferrite.app/Contents"
mkdir -p "$APPDIR/MacOS" "$APPDIR/Resources/vulkan/icd.d" "$APPDIR/Frameworks"
cp "$CARGO_TARGET_DIR/release/ferrite" "$APPDIR/MacOS/ferrite"
strip -S "$APPDIR/MacOS/ferrite"
cp "$MVK" "$APPDIR/Frameworks/libMoltenVK.dylib"
cat > "$APPDIR/Resources/vulkan/icd.d/MoltenVK_icd.json" <<'JSON'
{ "file_format_version": "1.0.0",
  "ICD": { "library_path": "../../../Frameworks/libMoltenVK.dylib", "api_version": "1.2.0", "is_portability_driver": true } }
JSON
ICONSET="$STAGE/ferrite.iconset"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
    cp "$ROOT/tools/package/assets/ferrite-$s.png" "$ICONSET/icon_${s}x${s}.png"
done
iconutil -c icns "$ICONSET" -o "$APPDIR/Resources/ferrite.icns"
cat > "$APPDIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Ferrite</string>
  <key>CFBundleIdentifier</key><string>org.ferrite.emulator</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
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
notices "$APPDIR/Resources/notices"
codesign --force --deep --sign - "$STAGE/Ferrite.app" || echo "(ad-hoc signing failed; the app may need right-click > Open)"
(cd "$STAGE" && ditto -c -k --keepParent Ferrite.app "$DIST/Ferrite-$VERSION-macos-$ARCH.zip")
rm -rf "$STAGE"
echo "wrote $DIST/Ferrite-$VERSION-macos-$ARCH.zip"
