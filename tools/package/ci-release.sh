#!/usr/bin/env bash
# Build the portable release resources or package an already trained native toolset.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
case "${1:-}" in
    resources)
        # resources NEW_DIRECTORY
        [[ $# = 2 ]]
        mkdir "$2"
        shared=$(cd "$2" && pwd)
        FERRITE_WEB_DIST="$shared/web" ports/web/build.sh
        cargo build --release --locked -p zxc --bin zxc
        install -m 755 "${CARGO_TARGET_DIR:-$root/target}/release/zxc" "$shared/host-zxc"
        python3 tools/qualification/programming-guides.py "$shared/host-zxc"
        mkdir "$shared/documents"
        "${FERRITE_PDF_PYTHON:-python3}" tools/package/manual.py "$shared/documents/Ferrite-Studio-Manual.pdf"
        pdf="$shared/documents/Ferrite-Studio-Manual.pdf"
        qpdf --check "$pdf"
        test "$(LC_ALL=C pdfinfo "$pdf" | awk '/^Pages:/ {print $2}')" = 200
        python3 tools/package/guide.py "$shared/documents"
        "${FERRITE_PDF_PYTHON:-python3}" tools/package/programming.py "$shared/Programming-Guides"
        for book in "$shared"/Programming-Guides/Ferrite-{C,BASIC,Game-Kit}-Guide.pdf; do qpdf --check "$book"; done
        python3 tools/package/games.py "$shared/documents/Ferrite-Spectrum-Games.zip" "$shared/host-zxc"
        ;;
    package)
        # package windows|linux SHARED_RESOURCES NATIVE_TOOLS NEW_OUTPUT_DIRECTORY
        [[ $# = 5 ]]
        case "$2" in
            windows) asset=Ferrite-Windows-x86_64.zip; suffix=windows-x86_64.zip ;;
            linux) asset=Ferrite-Linux-x86_64.tar.gz; suffix=linux-x86_64.tar.gz ;;
            *) echo "Unknown desktop platform: $2" >&2; exit 2 ;;
        esac
        shared=$(cd "$3" && pwd)
        export FERRITE_NATIVE_BIN_DIR
        FERRITE_NATIVE_BIN_DIR=$(cd "$4" && pwd)
        mkdir "$5"
        out=$(cd "$5" && pwd)
        staging=$(mktemp -d)
        trap 'rm -rf "$staging"' EXIT
        export FERRITE_DIST="$staging/dist" FERRITE_HOST_ZXC="$shared/host-zxc"
        export FERRITE_WEB_PORT="$shared/web" FERRITE_STUDIO_MANUAL="$shared/documents/Ferrite-Studio-Manual.pdf"
        export FERRITE_PROGRAMMERS_GUIDE="$shared/documents/Programmers-Guide.html"
        export FERRITE_PROGRAMMING_GUIDES="$shared/Programming-Guides"
        mkdir "$FERRITE_DIST"
        cp "$shared"/documents/{Ferrite-Studio-Manual.pdf,Programmers-Guide.html,Ferrite-Spectrum-Games.zip} "$FERRITE_DIST/"
        tools/package/"$2".sh
        archives=("$FERRITE_DIST"/ferrite-*-"$suffix")
        [[ ${#archives[@]} -eq 1 && -f "${archives[0]}" ]]
        check=(--native-tools "$FERRITE_NATIVE_BIN_DIR")
        if [[ "$2" == linux ]]; then
            check+=(--render "${FERRITE_SMOKE_EVIDENCE:-$staging/render}")
        fi
        "${FERRITE_CHECK_PYTHON:-python3}" tools/package/check-desktop.py "${archives[0]}" "$staging/check" "${check[@]}"
        install -m 644 "${archives[0]}" "$out/$asset"
        install -m 644 "$FERRITE_NATIVE_BIN_DIR/build-info.json" "$out/$2-build-info.json"
        ;;
    *) echo "Usage: $0 resources DIR | package {windows|linux} RESOURCES NATIVE_TOOLS DIR" >&2; exit 2 ;;
esac
