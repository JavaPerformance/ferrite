#!/usr/bin/env bash
# Linux release: dist/ferrite-VERSION-linux-ARCH.tar.gz (+ an AppImage if
# appimagetool is installed). Usage: tools/package/linux.sh
source "$(dirname "$0")/common.sh"
ARCH="$(uname -m)"
build_package "" "$@"
STAGE="$(mktemp -d "$DIST/.linux-XXXXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
PKG="$STAGE/ferrite-$VERSION-linux-$ARCH"
mkdir -p "$PKG/share/applications" "$PKG/share/icons/hicolor/256x256/apps"
install_tools "$PKG" "$CARGO_TARGET_DIR/release" "" strip
install_resources "$PKG"
for s in 16 32 48 64 128 256 512; do
    mkdir -p "$PKG/share/icons/hicolor/${s}x${s}/apps"
    cp "$ROOT/tools/package/assets/ferrite-$s.png" "$PKG/share/icons/hicolor/${s}x${s}/apps/ferrite.png"
done
cp "$ROOT/tools/package/assets/ferrite.desktop" "$PKG/share/applications/"
notices "$PKG"
sed "s/@RELEASE@/ferrite-$VERSION-linux-$ARCH/g" "$ROOT/tools/package/assets/linux-install.sh.in" > "$PKG/install.sh"
chmod 755 "$PKG/install.sh"
find "$PKG" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort > "$PKG/share/install-files"
tar -C "$STAGE" -czf "$STAGE/ferrite-$VERSION-linux-$ARCH.tar.gz" "ferrite-$VERSION-linux-$ARCH"
ln "$STAGE/ferrite-$VERSION-linux-$ARCH.tar.gz" "$DIST/ferrite-$VERSION-linux-$ARCH.tar.gz"
echo "wrote $DIST/ferrite-$VERSION-linux-$ARCH.tar.gz"

if command -v appimagetool >/dev/null; then
    APPDIR="$STAGE/Ferrite.AppDir"
    mkdir -p "$APPDIR/usr/bin"
    cp "$PKG"/{ferrite,zxc,zx-lang-server,ferrite-mcp} "$APPDIR/usr/bin/"
    mkdir -p "$APPDIR/usr/share/ferrite"
    cp -R "$PKG"/{games,web-port,screenshots,licenses,AGENTS.md,AI-REFERENCE.md,Programming-Guides,Programmers-Guide.html,Ferrite-Studio-Manual.pdf,README.md,RELEASE-NOTES.md,LICENSE,ROMS-COPYRIGHT.txt,LLVM-NOTICES.txt,THIRD-PARTY-LICENSES.txt,THIRD-PARTY-NOTICES.txt} "$APPDIR/usr/share/ferrite/"
    cp -r "$PKG/share" "$APPDIR/usr/"
    cp "$ROOT/tools/package/assets/ferrite.desktop" "$APPDIR/"
    cp "$ROOT/tools/package/assets/ferrite-256.png" "$APPDIR/ferrite.png"
    printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/bin/ferrite" "$@"\n' > "$APPDIR/AppRun"
    chmod +x "$APPDIR/AppRun"
    ARCH="$ARCH" appimagetool "$APPDIR" "$STAGE/Ferrite-$VERSION-$ARCH.AppImage"
    ln "$STAGE/Ferrite-$VERSION-$ARCH.AppImage" "$DIST/Ferrite-$VERSION-$ARCH.AppImage"
    echo "wrote $DIST/Ferrite-$VERSION-$ARCH.AppImage"
else
    echo "(appimagetool not installed: no AppImage)"
fi
rm -rf "$STAGE"
