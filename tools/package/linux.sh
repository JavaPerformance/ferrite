#!/usr/bin/env bash
# Linux release: dist/ferrite-VERSION-linux-ARCH.tar.gz (+ an AppImage if
# appimagetool is installed). Usage: tools/package/linux.sh [--features llvm]
source "$(dirname "$0")/common.sh"
ARCH="$(uname -m)"
(cd "$APP" && cargo build --release "$@")
STAGE="$(mktemp -d)"
PKG="$STAGE/ferrite-$VERSION-linux-$ARCH"
mkdir -p "$PKG/share/applications" "$PKG/share/icons/hicolor/256x256/apps"
install -m755 "$CARGO_TARGET_DIR/release/ferrite" "$PKG/ferrite"
strip "$PKG/ferrite"   # the build keeps line tables for backtraces; the package does not
for s in 16 32 48 64 128 256 512; do
    mkdir -p "$PKG/share/icons/hicolor/${s}x${s}/apps"
    cp "$ROOT/tools/package/assets/ferrite-$s.png" "$PKG/share/icons/hicolor/${s}x${s}/apps/ferrite.png"
done
cp "$ROOT/tools/package/assets/ferrite.desktop" "$PKG/share/applications/"
notices "$PKG"
tar -C "$STAGE" -czf "$DIST/ferrite-$VERSION-linux-$ARCH.tar.gz" "ferrite-$VERSION-linux-$ARCH"
echo "wrote $DIST/ferrite-$VERSION-linux-$ARCH.tar.gz"

if command -v appimagetool >/dev/null; then
    APPDIR="$STAGE/Ferrite.AppDir"
    mkdir -p "$APPDIR/usr/bin"
    cp "$PKG/ferrite" "$APPDIR/usr/bin/"
    cp -r "$PKG/share" "$APPDIR/usr/"
    cp "$ROOT/tools/package/assets/ferrite.desktop" "$APPDIR/"
    cp "$ROOT/tools/package/assets/ferrite-256.png" "$APPDIR/ferrite.png"
    printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/bin/ferrite" "$@"\n' > "$APPDIR/AppRun"
    chmod +x "$APPDIR/AppRun"
    ARCH="$ARCH" appimagetool "$APPDIR" "$DIST/Ferrite-$VERSION-$ARCH.AppImage"
    echo "wrote $DIST/Ferrite-$VERSION-$ARCH.AppImage"
else
    echo "(appimagetool not installed: no AppImage)"
fi
rm -rf "$STAGE"
