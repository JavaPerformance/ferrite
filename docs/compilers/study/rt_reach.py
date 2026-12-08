#!/usr/bin/env python3
"""zxc runtime bytes linked per program against the bytes reachable from
the compiled C (calls and jumps, transitively through the runtime).
usage: rt_reach.py DIR (collect.py's DIR/zxc-rel/work with .lst and .fdbg)"""
import glob, json, re, sys, collections
tot = collections.Counter()
for f in sorted(glob.glob(sys.argv[1] + "/*.fdbg")):
    d = json.load(open(f))
    rt = {fn["symbol"]: fn["ranges"] for fn in d["functions"] if fn["lang"] != "c" and fn["symbol"] not in ("__zxc_start", "__zxc_exit")}
    cf = [fn["ranges"] for fn in d["functions"] if fn["lang"] == "c"]
    lines = []
    for l in open(f[:-5] + ".lst"):
        m = re.match(r"^([0-9A-F]{4}) ([0-9A-F]*)\s+(.*)$", l.rstrip("\n"))
        if m and m.group(2):
            lines.append((int(m.group(1), 16), m.group(3)))
    def refs(ranges):
        out = set()
        for a, t in lines:
            if any(lo <= a < lo + n for lo, n in ranges):
                out |= set(re.findall(r"\b(__zxc_\w+)", t))
        return out
    seen, work = set(), set()
    for r in cf:
        work |= refs(r)
    work |= refs(next(fn["ranges"] for fn in d["functions"] if fn["symbol"] == "__zxc_start"))
    while work:
        s = work.pop()
        if s in seen or s not in rt:
            continue
        seen.add(s)
        work |= refs(rt[s]) - seen
    linked = sum(n for r in rt.values() for _, n in r)
    used = sum(n for s in seen for _, n in rt[s])
    tot["linked"] += linked
    tot["reachable"] += used
print(dict(tot))
