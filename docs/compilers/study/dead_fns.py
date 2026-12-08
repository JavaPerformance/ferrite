#!/usr/bin/env python3
"""C functions zxc emitted that nothing references (no call, jump or
address load anywhere in the program's listing): kept only because they
are not static. usage: dead_fns.py FILE.lst... (with FILE.fdbg beside)"""
import json, re, sys
tot_b = tot_all = n = 0
for lst in sys.argv[1:]:
    d = json.load(open(lst[:-4] + ".fdbg"))
    text = [l[14:] for l in open(lst) if re.match(r"^[0-9A-F]{4} [0-9A-F]+ ", l)]
    body = "\n".join(text)
    for f in d["functions"]:
        if f["lang"] != "c" or f["symbol"] == "_main":
            continue
        size = sum(r[1] for r in f["ranges"])
        tot_all += size
        if not re.search(r"\b" + re.escape(f["symbol"]) + r"\b", body):
            tot_b += size; n += 1
            print(f"{lst.rsplit('/', 1)[-1]:32} {f['name']:20} {size:5}")
print(f"unreferenced: {n} functions, {tot_b} bytes (of {tot_all} bytes of non-main C functions)")
