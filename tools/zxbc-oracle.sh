#!/bin/sh
# Install the development oracle for the BASIC frontend: Boriel's zxbc in
# an isolated Python virtual environment under target/ (never bundled, never
# a runtime dependency; docs/compilers/DESIGN.md, "The zxbc fallback").
#
# Clean room: zxbc is only ever RUN. Nobody working on zxc reads its
# sources, including the installed package files.
#
# usage: tools/zxbc-oracle.sh [VERSION]     (default 1.19.0; it needs
#        Python 3.14; 1.18.7 works with older Pythons)
set -eu
version="${1:-1.19.0}"
root="$(cd "$(dirname "$0")/.." && pwd)"
venv="$root/target/zxbc-venv"
py=""
for p in python3.14 python3.13 python3.12 python3; do
    if command -v "$p" >/dev/null 2>&1; then py="$p"; break; fi
done
[ -n "$py" ] || { echo "no python3 found" >&2; exit 1; }
if [ ! -x "$venv/bin/zxbc" ]; then
    "$py" -m venv "$venv"
    "$venv/bin/pip" install --quiet "zxbasic==$version" || {
        echo "zxbasic $version did not install with $py; try: $0 1.18.7" >&2
        exit 1
    }
fi
"$venv/bin/zxbc" --version
