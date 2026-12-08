#!/usr/bin/env bash
# QEMU test of the firmware (no board needed): builds the FERRITE_QEMU variant (display and
# USB host link stubbed, a fixed script sends hello.tap, horace.tzx, a 128K snapshot and
# commands, see main/qemu_stubs.c) and runs it in Espressif's QEMU with -icount, so that
# esp_timer measures executed instructions: shift=2 is 4 ns per instruction, i.e. a CPU
# at 250 MHz with IPC 1. The board's real time is longer (cache/PSRAM stalls).
# QEMU's octal PSRAM model crashes, so this build uses quad PSRAM (sdkconfig.qemu).
#
#   qemu/run.sh [LOG]      (needs: python $IDF_PATH/tools/idf_tools.py install qemu-xtensa)
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
LOG="${1:-$HERE/build-qemu/qemu.log}"
SHIFT="${ICOUNT_SHIFT:-2}"
# shellcheck disable=SC1091
. "$HOME/esp/esp-idf/export.sh" >/dev/null 2>&1
cd "$HERE"
idf.py -B build-qemu -DFERRITE_QEMU=1 -DSDKCONFIG=build-qemu/sdkconfig \
    -DSDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.qemu" build >/dev/null
cd build-qemu
python -m esptool --chip=esp32s3 merge-bin --output=qemu_flash.bin --pad-to-size=16MB @flash_args >/dev/null
[ -f qemu_efuse.bin ] || python - <<'PY'
import binascii
open('qemu_efuse.bin','wb').write(binascii.unhexlify('00'*38 + '0c' + '00'*(1024-39)))
PY
QEMU="$(ls -d "$HOME"/.espressif/tools/qemu-xtensa/*/qemu/bin | tail -1)/qemu-system-xtensa"
echo "running QEMU (log: $LOG)"
rm -f "$LOG"
"$QEMU" -M esp32s3 -m 8M -display none -monitor none \
    -icount shift="$SHIFT" \
    -drive file=qemu_flash.bin,if=mtd,format=raw \
    -drive file=qemu_efuse.bin,if=none,format=raw,id=efuse \
    -global driver=nvram.esp32s3.efuse,property=drive,value=efuse \
    -global driver=timer.esp32s3.timg,property=wdt_disable,value=true \
    -serial file:"$LOG" </dev/null >/dev/null 2>&1 &
PID=$!
END=$((SECONDS + ${QEMU_TIMEOUT:-1800}))
while kill -0 $PID 2>/dev/null && [ $SECONDS -lt $END ]; do
    grep -q -E "QEMU-DONE|abort\(\)|Guru Meditation|panic" "$LOG" 2>/dev/null && break
    sleep 2
done
kill $PID 2>/dev/null || true
grep -E "ferrite|script|QEMU-DONE|abort|Guru|panic" "$LOG" || true
