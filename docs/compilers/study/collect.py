#!/usr/bin/env python3
"""Build every corpus program with zxc (release, -Os) and SDCC (default,
--opt-code-size, --opt-code-size with a high --max-allocs-per-node) and
write per-function instruction lists (JSON) for classify.py.

usage: collect.py OUTDIR FILE.c...      (2 parallel jobs)
Each config writes OUTDIR/<config>/<stem>.json:
  {"fn": [[bytes, "normalised instruction"], ...], ...}
"""
import json, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

ZXC = "/root/thingy/ferrite/target/agent-study/release/zxc"
HI_ALLOCS = os.environ.get("HI_ALLOCS", "100000")
CONFIGS = {
    "zxc-rel": ["--release"],
    "zxc-os": ["-Os"],
    "sdcc": [],
    "sdcc-os": ["--opt-code-size"],
    "sdcc-os-hi": ["--opt-code-size", "--max-allocs-per-node", HI_ALLOCS],
}
DATA = re.compile(r"^\s*\.?(db|dw|defb|defw|defs|ds|ascii|asciz|byte|word|str|dm)\b", re.I)


def norm(s):
    s = s.split(";")[0].strip().lower().replace("#", "")
    s = re.sub(r"\s+", " ", s)
    # SDCC "ld a, -2 (ix)" -> "ld a,(ix-2)"
    s = re.sub(r"(-?\w+) \((ix|iy)\)", lambda m: "(%s%s%s)" % (m.group(2), "" if m.group(1).startswith("-") else "+", m.group(1)), s)
    s = re.sub(r",\s+", ",", s)
    s = s.replace("(ix+0)", "(ix+0)")
    return s


def zxc_parse(lst, fdbg):
    d = json.load(open(fdbg))
    fns = [(f["name"], r[0], r[0] + r[1]) for f in d["functions"] if f.get("lang") == "c" for r in f["ranges"]]
    lines = []
    for l in open(lst):
        m = re.match(r"^([0-9A-F]{4}) ([0-9A-F]*)\s+(.*)$", l.rstrip("\n"))
        if not m:
            continue
        a, hexs, src = int(m.group(1), 16), m.group(2), l[14:].rstrip("\n")
        lines.append((a, hexs, src))
    out = {}
    for i, (a, hexs, src) in enumerate(lines):
        if not hexs or not src.startswith(" "):
            continue
        nxt = next((x[0] for x in lines[i + 1:] if x[0] != a), a + len(hexs) // 2)
        n = len(hexs) // 2 if len(hexs) < 8 else nxt - a
        for name, lo, hi in fns:
            if lo <= a < hi:
                t = norm(src)
                if DATA.match(t):
                    t = "<data>"
                out.setdefault(name, []).append([n, t])
                break
    return out


def sdcc_parse(lst):
    out = {}
    area, fn = None, None
    for l in open(lst, errors="replace"):
        l = l.rstrip("\n")
        m = None
        if re.match(r"^    [0-9A-F]{8} ", l):
            r = re.match(r"^\s*(?:\[\s*\d+\])?\s*(\d+)\s(.*)$", l[30:])
            if r:
                m = (re.findall(r"[0-9A-F]{2}", l[13:30]), r.group(2))
        if not m:
            m2 = re.match(r"^\s+\d+\s(.*)$", l)
            if m2:
                src = m2.group(1)
                f = re.match(r"^; Function (\w+)", src)
                if f:
                    fn = f.group(1)
                a = re.match(r"^\s*\.area\s+(\w+)", src)
                if a:
                    area = a.group(1)
            continue
        hexs, src = m
        a = re.match(r"^\s*\.area\s+(\w+)", src)
        if a:
            area = a.group(1)
            continue
        if not hexs or area != "_CODE" or fn is None:
            continue
        t = norm(src)
        if DATA.match(t) or t.startswith("."):
            t = "<data>"
        out.setdefault(fn, []).append([len(hexs), t])
    return out


def run(job):
    outdir, cfg, path = job
    stem = os.path.basename(path)[:-2]
    d = os.path.join(outdir, cfg)
    os.makedirs(d, exist_ok=True)
    js = os.path.join(d, stem + ".json")
    if os.path.exists(js):
        return
    work = os.path.join(d, "work")
    os.makedirs(work, exist_ok=True)
    src = open(path).read()
    open(os.path.join(work, stem + ".c"), "w").write(src)
    inc = os.environ.get("STUDY_INC", "").split(":") if os.environ.get("STUDY_INC") else []
    try:
        if cfg.startswith("zxc"):
            args = [ZXC, stem + ".c", *CONFIGS[cfg], "--emit", "lst", "--emit", "fdbg"] + sum((["-I", i] for i in inc), [])
            subprocess.run(["nice", "-n", "10", *args], cwd=work, check=True, capture_output=True, timeout=120)
            res = zxc_parse(os.path.join(work, stem + ".lst"), os.path.join(work, stem + ".fdbg"))
        else:
            args = ["sdcc", "-mz80", "--std-c99", "-c", *CONFIGS[cfg], stem + ".c"] + sum((["-I", i] for i in inc), [])
            subprocess.run(["nice", "-n", "10", *args], cwd=work, check=True, capture_output=True, timeout=int(os.environ.get("SDCC_TIMEOUT", "300")))
            res = sdcc_parse(os.path.join(work, stem + ".lst"))
    except subprocess.TimeoutExpired:
        res = {"__error__": "timeout"}
    except subprocess.CalledProcessError as e:
        res = {"__error__": (e.stderr or b"")[-400:].decode(errors="replace")}
    json.dump(res, open(js, "w"))


def main():
    outdir, files = sys.argv[1], sys.argv[2:]
    cfgs = os.environ.get("CFGS", ",".join(CONFIGS)).split(",")
    jobs = [(outdir, c, f) for f in files for c in cfgs]
    with ThreadPoolExecutor(2) as ex:
        list(ex.map(run, jobs))


if __name__ == "__main__":
    main()
