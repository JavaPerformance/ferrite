#!/usr/bin/env python3
"""Z80 instruction size from (normalised) assembler text, for zxc's
build.asm of the games (no listing). Checked against the corpus listings:
`z80size.py check DIR` (DIR/zxc-rel/*.json from collect.py).
`z80size.py game build.asm sizes.txt NAME` writes NAME.json (per C function
instruction lists) for classify.py; sizes.txt is m9_sizes' table (which
symbols are C functions)."""
import json, glob, re, sys

R8 = {"a", "b", "c", "d", "e", "h", "l"}
XR8 = {"ixh", "ixl", "iyh", "iyl"}
R16 = {"bc", "de", "hl", "sp", "af", "af'"}
ONE = {"nop", "ret", "exx", "daa", "cpl", "scf", "ccf", "rla", "rra", "rlca", "rrca", "halt", "di", "ei"}
TWO = {"neg", "ldir", "ldi", "lddr", "ldd", "cpir", "cpi", "cpdr", "cpd", "reti", "retn", "rld", "rrd", "ini", "inir",
       "outi", "otir", "ind", "indr", "outd", "otdr"}
CB = {"rlc", "rrc", "rl", "rr", "sla", "sra", "srl", "sll", "bit", "set", "res"}
ALU = {"add", "adc", "sub", "sbc", "and", "or", "xor", "cp"}
CC = {"z", "nz", "c", "nc", "po", "pe", "p", "m"}


def idx(x):
    return x.startswith("(ix") or x.startswith("(iy")


def size(t):
    p = t.split(" ", 1)
    m = p[0]
    o = p[1].split(",") if len(p) > 1 else []
    if m in ONE:
        return 1 if not o else 1  # ret cc
    if m in TWO:
        return 2
    if m in ("jp",):
        if o[-1] == "(hl)":
            return 1
        if o[-1] in ("(ix)", "(iy)"):
            return 2
        return 3
    if m == "call":
        return 3
    if m in ("jr", "djnz"):
        return 2
    if m == "rst":
        return 1
    if m in ("push", "pop"):
        return 2 if o[0] in ("ix", "iy") else 1
    if m == "ex":
        return 2 if "ix" in o or "iy" in o else 1
    if m == "im":
        return 2
    if m in ("in", "out"):
        return 2
    if m in CB:
        x = o[-1]
        return 4 if idx(x) else 2
    if m in ("inc", "dec"):
        x = o[0]
        if x in ("ix", "iy") or x in XR8:
            return 2
        if idx(x):
            return 3
        return 1
    if m in ALU:
        if m in ("add", "adc", "sbc") and len(o) == 2 and o[0] in ("hl", "ix", "iy"):
            if o[0] == "hl":
                return 1 if m == "add" else 2
            return 2
        x = o[-1]
        if x in R8 or x == "(hl)":
            return 1
        if x in XR8:
            return 2
        if idx(x):
            return 3
        return 2
    if m == "ld":
        d, s = o[0], o[1]
        if d in ("i", "r") or s in ("i", "r"):
            return 2
        if d == "sp":
            if s == "hl":
                return 1
            if s in ("ix", "iy"):
                return 2
            return 4 if s.startswith("(") else 3
        if d in R8 and s in R8:
            return 1
        if (d in XR8 or s in XR8):
            return 2 if (d in R8 | XR8 and s in R8 | XR8) else 3
        if idx(d) or idx(s):
            return 4 if not (d in R8 or s in R8) else 3
        if d == "(hl)" or s == "(hl)":
            return 1 if (d in R8 or s in R8) else 2
        if d in ("(bc)", "(de)") or s in ("(bc)", "(de)"):
            return 1
        if d in R8:  # ld a,(nn) / ld r,n
            return 3 if s.startswith("(") else 2
        if s in R8:  # ld (nn),a
            return 3
        if d in ("ix", "iy") or s in ("ix", "iy"):
            return 4
        if d == "hl" or s == "hl":
            return 3
        if d in ("bc", "de") or s in ("bc", "de", "sp"):
            return 4 if (d.startswith("(") or s.startswith("(")) else 3
    raise ValueError(t)


def check(d):
    bad, n = {}, 0
    for f in glob.glob(d + "/zxc-rel/*.json"):
        for fn, v in json.load(open(f)).items():
            for b, t in v:
                if t == "<data>":
                    continue
                n += 1
                try:
                    s = size(t)
                except Exception:
                    s = -1
                if s != b:
                    bad[t] = (b, s)
    print(n, "instructions,", len(bad), "forms wrong")
    for t, v in list(bad.items())[:40]:
        print(v, t)


def game(asm, sizes, name):
    sys.path.insert(0, __file__.rsplit("/", 1)[0])
    from collect import norm
    fns = set()
    for l in open(sizes):
        m = re.match(r"^\s+\d+ (_\w+)$", l)
        if m:
            fns.add(m.group(1))
    out, cur = {}, None
    for l in open(asm, errors="replace"):
        l = l.rstrip("\n")
        lab = re.match(r"^([A-Za-z_][\w]*):", l)
        if lab:
            cur = lab.group(1) if lab.group(1) in fns else None
            continue
        if cur is None or not l.startswith((" ", "\t")):
            continue
        t = norm(l)
        if not t or t.startswith(";"):
            continue
        if re.match(r"^(db|dw|defb|defw|defs|ds|align|org|if|endif|else|include|incbin|equ)\b", t) or " equ " in t:
            out.setdefault(cur.lstrip("_").removesuffix("__b"), []).append([0, "<data>"])
            continue
        try:
            s = size(t)
        except Exception:
            print("??", t, file=sys.stderr)
            continue
        out.setdefault(cur[1:].removesuffix("__b"), []).append([s, t])
    json.dump(out, open(name + ".json", "w"))
    print(name, len(out), "functions", sum(b for v in out.values() for b, _ in v), "bytes")


if __name__ == "__main__":
    if sys.argv[1] == "check":
        check(sys.argv[2])
    else:
        game(*sys.argv[2:5])
