#!/usr/bin/env bash
# Build Ferrite for the board and write it to ota_1 (0x420000, where the C Spectrum app
# lives; CHIP-8 in ota_0, the bootloader and the partition table are not touched).
#
#   ./flash.sh [PORT] [--boot]      --boot: also make ota_1 the boot app (writes otadata)
#   ./flash.sh --restore [PORT]     put the C Spectrum app back from the backup
#
# Before the first write, the current ota_1 is saved to
# /root/thingy/backup/ota1-c-spectrum.bin (and read back to verify); flashing stops if
# that fails. Switching between the apps at run time: hold both buttons 2 s, or
# keybridge --no-window --cmd switch.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
BACKUP="$ROOT/backup/ota1-c-spectrum.bin"
OTA1=0x420000
OTA1_SIZE=0x400000
RESTORE=0
BOOT=0
PORT=/dev/ttyACM0
for a in "$@"; do
    case "$a" in
        --restore) RESTORE=1 ;;
        --boot) BOOT=1 ;;
        *) PORT="$a" ;;
    esac
done
# shellcheck disable=SC1091
. "$HOME/esp/esp-idf/export.sh" >/dev/null 2>&1
ESPTOOL=(python -m esptool --chip esp32s3 -p "$PORT" -b 921600)

if [ "$RESTORE" = 1 ]; then
    [ -f "$BACKUP" ] || { echo "no backup at $BACKUP" >&2; exit 1; }
    echo "== restoring the C Spectrum app into ota_1 from $BACKUP"
    "${ESPTOOL[@]}" --after hard-reset write-flash "$OTA1" "$BACKUP"
    exit 0
fi

if [ ! -f "$BACKUP" ]; then
    echo "== backing up ota_1 to $BACKUP"
    mkdir -p "$(dirname "$BACKUP")"
    "${ESPTOOL[@]}" --after no-reset read-flash "$OTA1" "$OTA1_SIZE" "$BACKUP.tmp"
    "${ESPTOOL[@]}" --after no-reset verify-flash "$OTA1" "$BACKUP.tmp"
    mv "$BACKUP.tmp" "$BACKUP"
    sha256sum "$BACKUP" > "$BACKUP.sha256"
fi

echo "== building"
(cd "$HERE" && { [ -f sdkconfig ] || idf.py set-target esp32s3 >/dev/null; } && idf.py build >/dev/null)
echo "== writing build/ferrite.bin to ota_1 ($OTA1)"
"${ESPTOOL[@]}" --after no-reset write-flash "$OTA1" "$HERE/build/ferrite.bin"
if [ "$BOOT" = 1 ]; then
    echo "== selecting ota_1 as the boot app"
    python "$IDF_PATH/components/app_update/otatool.py" --port "$PORT" switch_ota_partition --slot 1 >/dev/null
fi
"${ESPTOOL[@]}" --after hard-reset chip-id >/dev/null 2>&1 || true
echo "done"
