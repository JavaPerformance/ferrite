#!/usr/bin/env python3
"""Summarise a qemu/tbprof profile (pc, instructions, executions per TB start).

    symbolize.py ELF PROFILE.tsv [FRAMES]

Prints instructions per frame by function (the symbol containing the TB) and by
innermost inlined function / source line (addr2line -i), so that code inlined into
the giant Z80 dispatcher (bus accesses, contention, video) is attributed to itself.
"""
import bisect
import collections
import os
import subprocess
import sys


def tool(name):
    for d in os.environ.get("PATH", "").split(":"):
        p = os.path.join(d, "xtensa-esp32s3-elf-" + name)
        if os.path.exists(p):
            return p
    raise SystemExit("xtensa-esp32s3-elf-%s not on PATH (source export.sh)" % name)


def main():
    elf, prof = sys.argv[1], sys.argv[2]
    frames = float(sys.argv[3]) if len(sys.argv) > 3 else 1.0
    rows = []
    for line in open(prof):
        pc, ins, ex = line.split()
        rows.append((int(pc, 16), int(ins), int(ex)))
    total = sum(r[1] for r in rows)

    syms = []
    out = subprocess.run([tool("nm"), "-S", "-C", "--defined-only", elf], capture_output=True, text=True).stdout
    for l in out.splitlines():
        parts = l.split(None, 3)
        if len(parts) == 4 and parts[2].lower() in ("t", "w"):
            syms.append((int(parts[0], 16), int(parts[1], 16), parts[3]))
    syms.sort()
    starts = [s[0] for s in syms]

    def sym(pc):
        i = bisect.bisect_right(starts, pc) - 1
        if i >= 0 and syms[i][0] <= pc < syms[i][0] + syms[i][1]:
            return syms[i][2]
        return "?%08x" % pc

    by_fn = collections.Counter()
    for pc, ins, _ in rows:
        by_fn[sym(pc)] += ins

    # Innermost inlined frame per pc.
    pcs = [r[0] for r in rows]
    # addr2line -a prints each address, then (function, file:line) pairs from the
    # innermost inlined frame outwards.
    inner = {}
    proc = subprocess.Popen([tool("addr2line"), "-f", "-i", "-C", "-a", "-e", elf], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, text=True)
    data, _ = proc.communicate("".join("0x%x\n" % p for p in pcs))
    cur = None
    lines = data.splitlines()
    i = 0
    while i < len(lines):
        l = lines[i]
        if l.startswith("0x"):
            cur = int(l, 16)
            i += 1
            if i + 1 < len(lines):
                fn, loc = lines[i], lines[i + 1]
                inner[cur] = (fn, loc.split(" (discriminator")[0])
            i += 2
            while i < len(lines) and not lines[i].startswith("0x"):
                i += 2
            continue
        i += 1
    by_inner = collections.Counter()
    by_line = collections.Counter()
    for pc, ins, _ in rows:
        fn, loc = inner.get(pc, ("?", "?"))
        short = fn.split("::<")[0]
        if len(short) > 90:
            short = short[:90]
        by_inner[short] += ins
        loc = loc.replace("/root/thingy/ferrite/crates/", "").replace("/root/.rustup/toolchains/esp/lib/rustlib/src/rust/library/", "std:")
        by_line[loc + "  " + short[-50:]] += ins

    print("total %.0f instructions per frame (%d frames)" % (total / frames, frames))
    print("\n-- by function (symbol containing the code)")
    for k, v in by_fn.most_common(25):
        print("%9.0f %5.1f%%  %s" % (v / frames, 100.0 * v / total, k[:120]))
    print("\n-- by innermost inlined function")
    for k, v in by_inner.most_common(40):
        print("%9.0f %5.1f%%  %s" % (v / frames, 100.0 * v / total, k[:120]))
    print("\n-- by source line")
    for k, v in by_line.most_common(40):
        print("%9.0f %5.1f%%  %s" % (v / frames, 100.0 * v / total, k[:140]))


if __name__ == "__main__":
    main()
