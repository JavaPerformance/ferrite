#!/usr/bin/env python3
"""SDCC's _CODE bytes per program split into the program's own code, crt0
and library modules, from the scoreboard's link maps (sdcc -mz80 --std-c99).
usage: sdcc_maps.py MAPDIR"""
import glob, re, sys, collections
tot = collections.Counter(); libs = collections.Counter()
for f in sorted(glob.glob(sys.argv[1] + "/*.map")):
    stem = f.rsplit("/", 1)[1][:-4]
    t = open(f).read()
    s = int(re.search(r"([0-9A-F]{8})  s__CODE", t).group(1), 16)
    l = int(re.search(r"([0-9A-F]{8})  l__CODE", t).group(1), 16)
    syms = sorted({(int(a, 16), m) for a, n, m in re.findall(r"^\s+([0-9A-F]{8})  (\S+)\s+(\S+)\s*$", t, re.M) if s <= int(a, 16) < s + l})
    for i, (a, m) in enumerate(syms):
        e = syms[i + 1][0] if i + 1 < len(syms) else s + l
        k = "C" if m == stem else ("crt0" if m == "crt0" else "lib")
        tot[k] += e - a
        if k == "lib":
            libs[m] += e - a
    tot["all"] += l
print(dict(tot))
print(libs.most_common(15))
