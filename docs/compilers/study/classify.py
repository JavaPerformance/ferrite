#!/usr/bin/env python3
"""Attribute the bytes of per-function instruction lists (collect.py's
JSON) to classes, and compare two configurations function by function.

usage: classify.py DIR CFG_A CFG_B [--top N] [--list FN...]
  DIR/CFG/<prog>.json from collect.py. Prints the class table for both
  configurations (programs both compiled), the per-function gap table,
  and side-by-side listings of the N largest gaps (and the N largest wins
  of A).
"""
import glob, json, os, re, sys

REG8 = {"a", "b", "c", "d", "e", "h", "l", "ixh", "ixl", "iyh", "iyl"}
REG16 = {"bc", "de", "hl", "sp", "ix", "iy"}
ALU8 = {"add", "adc", "sub", "sbc", "and", "or", "xor", "inc", "dec", "neg", "cpl", "rla", "rra", "rlca", "rrca",
        "rl", "rr", "rlc", "rrc", "sla", "sra", "srl", "sll", "set", "res", "daa", "scf", "ccf", "rld", "rrd"}
CLASSES = ["args+calls", "frame/local", "moves+push/pop", "16-bit arith", "helper calls", "branches+compares",
           "constants", "other: 8-bit ALU", "other: global mem", "other: pointer mem", "other: misc"]
MAIN = ["args+calls", "frame/local", "moves+push/pop", "16-bit arith", "helper calls", "branches+compares",
        "constants", "other"]


def is_num(x):
    return re.fullmatch(r"[-+]?(0x[0-9a-f]+|\$[0-9a-f]+|[0-9]+|[0-9a-f]+h)", x) is not None


def split(t):
    p = t.split(" ", 1)
    return p[0], (p[1].split(",") if len(p) > 1 else [])


def is_helper(x):
    return x.startswith("__") and x != "___sdcc_enter_ix"


def classify_fn(fn, ins):
    """Return a list of class names, one per instruction."""
    n = len(ins)
    cls = [None] * n
    ops = [split(t) for _, t in ins]
    own = "__f_" + fn
    control = {"jp", "jr", "djnz", "ret", "reti", "retn", "call", "rst"}
    # Calls: pushes before (not restored after) are arguments; pops of AF
    # and inc sp after are argument clean-up; matched push/pop are saves.
    for i, (m, o) in enumerate(ops):
        if m != "call" and m != "rst":
            continue
        pushes = []
        j = i - 1
        while j >= 0 and ops[j][0] not in control:
            if ops[j][0] == "push" and cls[j] is None:
                pushes.append(j)
            j -= 1
        pops = []
        k = i + 1
        while k < n and (ops[k][0] == "pop" or ins[k][1] == "inc sp"):
            pops.append(k)
            k += 1
        # SDCC: ld hl,N / add hl,sp / ld sp,hl after a call
        if k + 2 < n and ops[k][0] == "ld" and ops[k][1][:1] == ["hl"] and ins[k + 1][1] == "add hl,sp" and ins[k + 2][1] == "ld sp,hl":
            for q in (k, k + 1, k + 2):
                cls[q] = "args+calls"
        popped = [ops[q][1][0] for q in pops if ops[q][0] == "pop"]
        for q in pops:
            if ins[q][1] in ("pop af", "inc sp") and not (ops[q][0] == "pop" and any(ops[p][1] == ["af"] for p in pushes)):
                cls[q] = "args+calls"
        for p in pushes:
            r = ops[p][1][0]
            if r in popped:
                popped.remove(r)
                cls[p] = "moves+push/pop"
            else:
                cls[p] = "args+calls"
    for i, (m, o) in enumerate(ops):
        if cls[i]:
            continue
        t = ins[i][1]
        last = o[-1] if o else ""
        mem = [x for x in o if x.startswith("(")]
        if t == "<data>":
            c = "data"
        elif m in ("call", "rst"):
            c = "helper calls" if is_helper(last) else ("frame/local" if last == "___sdcc_enter_ix" else "args+calls")
        elif m in ("jp", "jr") and last and not last.startswith(".") and not last.startswith("(") and not re.match(r"^\d+\$$", last) and last not in ("z", "nz", "c", "nc"):
            c = "helper calls" if is_helper(last) else "args+calls"  # tail call
        elif m in ("jp", "jr", "djnz", "ret", "reti", "retn"):
            c = "branches+compares"
        elif m in ("cp", "bit") or t in ("or a", "and a"):
            c = "branches+compares"
        elif any(("(ix" in x or "(iy" in x) for x in o) or t in ("push ix", "pop ix", "add ix,sp", "add iy,sp", "ld sp,iy", "ld sp,ix", "ld sp,hl", "add hl,sp", "inc sp", "dec sp", "ex (sp),ix") or (m == "ld" and o[:1] in (["ix"], ["iy"])):
            c = "frame/local"
        elif m == "ld" and i + 1 < n and o[:1] == ["hl"] and is_num(last) and ins[i + 1][1] == "add hl,sp":
            c = "frame/local"
        elif any(own in x for x in o):
            c = "frame/local"
        elif any("__f_" in x for x in mem) or any(x.startswith("__f_") for x in o):
            c = "args+calls"  # another function's static frame: its arguments
        elif any("__zxc_" in x for x in mem):
            c = "helper calls"
        elif m == "ld" and len(o) == 2 and o[0] in REG8 and o[1] in REG8:
            c = "moves+push/pop"
        elif m in ("ex", "exx", "push", "pop"):
            c = "moves+push/pop"
        elif m in ("add", "adc", "sbc") and o[:1] and o[0] in ("hl", "ix", "iy") and len(o) == 2:
            c = "16-bit arith"
        elif m in ("inc", "dec") and o and o[0] in REG16:
            c = "16-bit arith"
        elif m == "ld" and len(o) == 2 and (o[0] in REG8 or o[0] in REG16) and not o[1].startswith("("):
            c = "constants"
        elif t == "xor a":
            c = "constants"
        elif mem and any(re.match(r"^\((?!hl\)|de\)|bc\)|ix|iy|sp\))", x) for x in mem):
            c = "other: global mem"
        elif mem or m in ("ldi", "ldir", "ldd", "lddr", "cpi", "cpir", "outi", "ini"):
            c = "other: pointer mem"
        elif m in ALU8:
            c = "other: 8-bit ALU"
        else:
            c = "other: misc"
        cls[i] = c
    return cls


def load(d, cfg):
    out = {}
    for f in sorted(glob.glob(os.path.join(d, cfg, "*.json"))):
        j = json.load(open(f))
        if "__error__" in j:
            continue
        out[os.path.basename(f)[:-5]] = j
    return out


def tally(prog):
    tot = {}
    for fn, ins in prog.items():
        for (b, t), c in zip(ins, classify_fn(fn, ins)):
            if c == "data":
                continue
            tot[c] = tot.get(c, 0) + b
    return tot


def code(ins):
    return sum(b for b, t in ins if t != "<data>")


def main():
    a = sys.argv
    d, ca, cb = a[1], a[2], a[3]
    top = int(a[a.index("--top") + 1]) if "--top" in a else 10
    A, B = load(d, ca), load(d, cb)
    progs = sorted(set(A) & set(B))
    ta, tb = {}, {}
    for p in progs:
        for k, v in tally(A[p]).items():
            ta[k] = ta.get(k, 0) + v
        for k, v in tally(B[p]).items():
            tb[k] = tb.get(k, 0) + v
    sa, sb = sum(ta.values()), sum(tb.values())
    print(f"## {len(progs)} programs both compiled: C function bytes {ca} {sa}, {cb} {sb} (ratio {sa / max(sb, 1):.2f})\n")
    print(f"| class | {ca} B | % | {cb} B | % | difference |")
    print("|---|---:|---:|---:|---:|---:|")
    for c in CLASSES:
        x, y = ta.get(c, 0), tb.get(c, 0)
        print(f"| {c} | {x} | {100 * x / sa:.1f} | {y} | {100 * y / sb:.1f} | {x - y:+d} |")
    print(f"| total | {sa} | | {sb} | | {sa - sb:+d} |\n")
    # per program
    print(f"| program | {ca} B | {cb} B | ratio |")
    print("|---|---:|---:|---:|")
    rows = []
    for p in progs:
        x = sum(code(v) for v in A[p].values())
        y = sum(code(v) for v in B[p].values())
        rows.append((x - y, p, x, y))
    for g, p, x, y in sorted(rows, reverse=True):
        print(f"| {p} | {x} | {y} | {x / max(y, 1):.2f} |")
    # per function (present in both)
    fr = []
    only_a, only_b = 0, 0
    for p in progs:
        for fn in set(A[p]) | set(B[p]):
            if fn in A[p] and fn in B[p]:
                fr.append((code(A[p][fn]) - code(B[p][fn]), p, fn))
            elif fn in A[p]:
                only_a += code(A[p][fn])
            else:
                only_b += code(B[p][fn])
    fr.sort()
    print(f"\nfunctions in both: {len(fr)}; bytes only in {ca}: {only_a}; only in {cb} (inlined or removed by {ca}): {only_b}\n")
    print(f"| function | {ca} B | {cb} B | gap | biggest class differences |")
    print("|---|---:|---:|---:|---|")

    def row(g, p, fn):
        x, y = tally({fn: A[p][fn]}), tally({fn: B[p][fn]})
        diffs = sorted(((x.get(c, 0) - y.get(c, 0), c) for c in CLASSES), key=lambda t: -abs(t[0]))[:3]
        ds = ", ".join(f"{c} {v:+d}" for v, c in diffs if v)
        print(f"| {p}:{fn} | {code(A[p][fn])} | {code(B[p][fn])} | {g:+d} | {ds} |")
    for g, p, fn in fr[::-1][:top]:
        row(g, p, fn)
    print("| ... | | | | |")
    for g, p, fn in fr[:top]:
        row(g, p, fn)
    if "--list" in a:
        for spec in a[a.index("--list") + 1:]:
            p, fn = spec.split(":")
            listing(ca, A[p][fn], cb, B[p][fn], f"{p}:{fn}")


def listing(ca, xa, cb, xb, title):
    print(f"\n### {title}\n\n```")
    ca_ = classify_fn(title.split(":")[1], xa)
    cb_ = classify_fn(title.split(":")[1], xb)
    print(f"{ca + ' (' + str(code(xa)) + ' B)':<44}| {cb} ({code(xb)} B)")
    for i in range(max(len(xa), len(xb))):
        l = f"{xa[i][1]:<34}{xa[i][0]:>2} {short(ca_[i]):<6}" if i < len(xa) else ""
        r = f"{xb[i][1]:<34}{xb[i][0]:>2} {short(cb_[i])}" if i < len(xb) else ""
        print(f"{l:<44}| {r}")
    print("```")


def short(c):
    return {"args+calls": "arg", "frame/local": "frame", "moves+push/pop": "move", "16-bit arith": "a16", "helper calls": "help",
            "branches+compares": "br", "constants": "const", "other: 8-bit ALU": "alu", "other: global mem": "glob",
            "other: pointer mem": "ptr", "other: misc": "misc", "data": "data"}.get(c, c)


if __name__ == "__main__":
    main()
