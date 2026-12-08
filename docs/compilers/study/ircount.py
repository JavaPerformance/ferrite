#!/usr/bin/env python3
"""IR instructions per function: zxc's --emit ir (after its passes) against
LLVM's -Oz IR (clang -Oz attributes, opt default<O2>).
usage: ircount.py ZXC.ir LLVM.ll"""
import re, sys
def zxc(p):
    out, cur = {}, None
    for l in open(p):
        m = re.match(r"^func @(\w+)", l)
        if m:
            cur = m.group(1); out[cur] = 0; continue
        if l.startswith("}"):
            cur = None; continue
        if cur and l.startswith("  ") and not re.match(r"^\s+(dbg\.|stmt|slot|var|scope|const )|^\s+%\d+ = const ", l):
            out[cur] += 1
    return out
def llvm(p):
    out, cur = {}, None
    for l in open(p):
        m = re.match(r"^define .*@(\w+)\(", l)
        if m:
            cur = m.group(1); out[cur] = 0; continue
        if l.startswith("}"):
            cur = None; continue
        if cur and l.startswith("  ") and "llvm.dbg" not in l and "llvm.lifetime" not in l:
            out[cur] += 1
    return out
z, l = zxc(sys.argv[1]), llvm(sys.argv[2])
both = sorted(set(z) & set(l), key=lambda f: -(z[f] - l[f]))
print(f"zxc {sum(z.values())} IR instructions in {len(z)} functions (constants not counted); LLVM {sum(l.values())} in {len(l)}")
print(f"functions in both: zxc {sum(z[f] for f in both)}, LLVM {sum(l[f] for f in both)}")
print("only zxc:", sorted(set(z) - set(l))[:20])
print("only LLVM:", sorted(set(l) - set(z))[:30])
for f in both[:15]:
    print(f"{f:24} zxc {z[f]:5} llvm {l[f]:5}")
print("...")
for f in both[-8:]:
    print(f"{f:24} zxc {z[f]:5} llvm {l[f]:5}")
