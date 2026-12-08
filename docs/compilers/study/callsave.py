#!/usr/bin/env python3
"""Estimate: values stored to the function's own static home just before a
call and loaded back just after it (within 8 instructions either side, no
branch between). PUSH/POP instead costs 2 bytes (HL/BC/DE) and 21 T.
usage: callsave.py DIR CFG [games-json-dir]"""
import glob, json, re, sys
def scan(fn, ins):
    saved = 0; n = 0
    ops = [t for _, t in ins]
    for i, t in enumerate(ops):
        if not t.startswith("call "):
            continue
        st = {}
        for j in range(i - 1, max(-1, i - 9), -1):
            if ops[j].split(" ")[0] in ("jp", "jr", "call", "ret", "djnz"):
                break
            m = re.match(r"ld \((__f_" + re.escape(fn) + r"[^)]*)\),(hl|de|bc)$", ops[j])
            if m:
                st[m.group(1)] = (m.group(2), ins[j][0])
        for k in range(i + 1, min(len(ops), i + 9)):
            if ops[k].split(" ")[0] in ("jp", "jr", "call", "ret", "djnz"):
                break
            m = re.match(r"ld (hl|de|bc),\((__f_" + re.escape(fn) + r"[^)]*)\)$", ops[k])
            if m and m.group(2) in st:
                saved += st[m.group(2)][1] + ins[k][0] - 2; n += 1
                del st[m.group(2)]
    return saved, n
tot = [0, 0]
files = glob.glob(f"{sys.argv[1]}/{sys.argv[2]}/*.json")
for f in files:
    for fn, ins in json.load(open(f)).items():
        if fn == "__error__":
            continue
        s, n = scan(fn, ins)
        tot[0] += s; tot[1] += n
print(f"{sys.argv[1]}/{sys.argv[2]}: {tot[1]} store/reload pairs around calls, {tot[0]} bytes saved by push/pop")
