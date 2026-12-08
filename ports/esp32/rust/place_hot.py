#!/usr/bin/env python3
"""place_hot.py RAW_LIB OUT_LIB OBJCOPY

Copies the Rust staticlib and renames the code sections of the functions listed in
hot_functions.txt to ".ferrite_hot"; main/ferrite.lf maps that section of this archive
to internal instruction RAM (no cache misses) instead of flash/PSRAM. ESP-IDF's linker
script lists such per-archive placements sorted by archive name, so OUT_LIB is named
libzz_*.a to come after libxtensa.a: its exception handlers must stay within reach of
the vectors' J instructions (+-128 KB), which ".iram1.*" (placed first) would break with
~110 KB of hot code. The list holds
substrings of demangled names (e.g. "<z80::Z80>::step_impl::<zx::bus::Bus>"); this
works on the core crates' functions without touching their source.
"""
import os
import re
import subprocess
import sys


def main():
    raw, out, objcopy = sys.argv[1:4]
    here = os.path.dirname(os.path.abspath(__file__))
    data = open(raw, "rb").read()
    open(out, "wb").write(data)
    patterns = []
    for line in open(os.path.join(here, "hot_functions.txt")):
        line = line.strip()
        if line and not line.startswith("#"):
            patterns.append(line)
    if not patterns:
        return
    nm = objcopy[: -len("objcopy")] + "nm"
    # Section names of the members: .text.<mangled>, one per function.
    objdump = objcopy[: -len("objcopy")] + "objdump"
    sections = subprocess.run([objdump, "-h", out], capture_output=True, text=True).stdout
    text_secs = set(m.group(1) for m in re.finditer(r"\s(\.text\.\S+)", sections))
    lit_secs = set(m.group(1) for m in re.finditer(r"\s(\.literal\.\S+)", sections))
    mangled = subprocess.run([nm, "--defined-only", out], capture_output=True, text=True).stdout.splitlines()
    demangled = subprocess.run([nm, "--defined-only", "-C", out], capture_output=True, text=True).stdout.splitlines()
    renames = {}
    hits = {p: 0 for p in patterns}
    for m, d in zip(mangled, demangled):
        pm, pd = m.split(None, 2), d.split(None, 2)
        if len(pm) < 3 or len(pd) < 3 or pm[1].lower() != "t":
            continue
        name, dname = pm[2], pd[2]
        for p in patterns:
            if p in dname:
                sec = ".text." + name
                if sec in text_secs and sec not in renames:
                    renames[sec] = ".ferrite_hot"
                    # Its literal pool must sit below the code (L32R reaches back
                    # 256 KB): .iram1.* is placed at the start of IRAM.
                    lit = ".literal." + name
                    if lit in lit_secs:
                        renames[lit] = ".iram1.ferrite_lit"
                    hits[p] += 1
    for p, n in hits.items():
        if n == 0:
            print("place_hot: warning: no function matches '%s'" % p)
    if renames:
        args = [objcopy]
        for old, new in sorted(renames.items()):
            args += ["--rename-section", "%s=%s" % (old, new)]
        args.append(out)
        subprocess.run(args, check=True)
    print("place_hot: %d functions moved to IRAM" % sum(1 for v in renames.values() if v == ".ferrite_hot"))


if __name__ == "__main__":
    main()
