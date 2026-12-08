#!/usr/bin/env bash
# Instruction profile of the firmware in QEMU (no board needed): builds the QEMU variant
# with the profiling script (main/qemu_stubs.c, QEMU_PROFILE), runs it with QEMU's
# execution trace piped into qemu/tbprof, and writes one profile per scripted interval
# (OUT.<n>.tsv: pc, instructions, executions) for CPU 1 (the emulator core).
# qemu/symbolize.py turns a profile into per-function / per-line tables.
#
#   qemu/profile.sh OUT_PREFIX
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:?usage: profile.sh OUT_PREFIX}"
# shellcheck disable=SC1091
. "$HOME/esp/esp-idf/export.sh" >/dev/null 2>&1
cd "$HERE"
idf.py -B build-qprof -DFERRITE_QEMU=1 -DFERRITE_QEMU_PROFILE=1 -DSDKCONFIG=build-qprof/sdkconfig \
    -DSDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.qemu" build >/dev/null
cd build-qprof
python -m esptool --chip=esp32s3 merge-bin --output=qemu_flash.bin --pad-to-size=16MB @flash_args >/dev/null
python - <<'PY'
import binascii
open('qemu_efuse.bin','wb').write(binascii.unhexlify('00'*38 + '0c' + '00'*(1024-39)))
PY
TBPROF="$HERE/build-qprof/tbprof"
gcc -O2 -o "$TBPROF" "$HERE/qemu/tbprof.c"
NM="$(dirname "$(command -v xtensa-esp32s3-elf-gcc)")/xtensa-esp32s3-elf-nm"
MARK="$("$NM" ferrite.elf | awk '$3 == "qemu_mark" {print $1}')"
QEMU="$(ls -d "$HOME"/.espressif/tools/qemu-xtensa/*/qemu/bin | tail -1)/qemu-system-xtensa"
echo "profiling (mark at 0x$MARK) -> $OUT.<n>.tsv"
"$QEMU" -M esp32s3 -m 8M -display none -monitor none \
    -d in_asm,exec,nochain -D /dev/stdout \
    -drive file=qemu_flash.bin,if=mtd,format=raw \
    -drive file=qemu_efuse.bin,if=none,format=raw,id=efuse \
    -global driver=nvram.esp32s3.efuse,property=drive,value=efuse \
    -global driver=timer.esp32s3.timg,property=wdt_disable,value=true \
    -serial file:"$OUT.serial.log" </dev/null 2>/dev/null | "$TBPROF" "$MARK" 1 "$OUT" &
PID=$!
while kill -0 $PID 2>/dev/null; do
    grep -q -E "QEMU-DONE|abort\\(\\)|Guru Meditation" "$OUT.serial.log" 2>/dev/null && break
    sleep 5
done
pkill -f "build-qprof/qemu_flash.bin" || true
wait || true
grep -E "ferrite|script|QEMU-DONE" "$OUT.serial.log" | tail -5
