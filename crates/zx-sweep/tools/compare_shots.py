#!/usr/bin/env python3
"""Compare the final screens of `ferrite-sweep tests` with the collection's
photos/screenshots of real machines (zxtests/x/screenshots), the way
tools/compare_refs.py does (each pixel quantised to 3 bits of colour).

    python3 crates/zx-sweep/tools/compare_shots.py [OUT/suites] [ZXTESTS_DIR]

Needs Pillow. Writes OUT/suites/photos.tsv. A program can have several
photos (models, timings, CPU makers): the closest one is reported. A
difference does not always mean a failure: the photo may show another
moment of the test, or need a key press the run did not make.
"""
import json, os, re, sys
from PIL import Image

out = sys.argv[1] if len(sys.argv) > 1 else "tmp/compat/suites"
src = sys.argv[2] if len(sys.argv) > 2 else "/root/thingy/third_party/zxtests/x"
shots_dir = os.path.join(src, "screenshots")


def base(name):
    name = re.sub(r"\.[A-Za-z0-9]+$", "", name)
    return re.sub(r"\[[^\]]*\]", "", name).strip()


def quant(p):
    return tuple(1 if c > 100 else 0 for c in p[:3])


def diff(a, b):
    if a.size != b.size:
        return None
    pa, pb = a.load(), b.load()
    return sum(quant(pa[x, y]) != quant(pb[x, y]) for y in range(a.height) for x in range(a.width))


refs = {}
for r in sorted(os.listdir(shots_dir)):
    key = base(r).split(" - ")[0].strip()
    refs.setdefault(key, []).append(r)

runs = json.load(open(os.path.join(out, "tests.json")))
rows = []
for t in runs:
    b = base(t["file"])
    cands = refs.get(b, [])
    if not cands:
        continue
    safe = "".join(c if c.isalnum() else "_" for c in t["file"])
    png = os.path.join(out, "shots", safe + ".png")
    if not os.path.exists(png):
        rows.append((t["file"], t["model"], "", None, "no screenshot"))
        continue
    mine = Image.open(png).convert("RGB")
    best = None
    for c in cands:
        try:
            ref = Image.open(os.path.join(shots_dir, c)).convert("RGB")
        except Exception:
            continue
        d = diff(mine, ref)
        if d is not None and (best is None or d < best[1]):
            best = (c, d)
    if best is None:
        rows.append((t["file"], t["model"], "", None, "photo size differs"))
    else:
        verdict = "identical" if best[1] == 0 else ("close" if best[1] < 0.01 * mine.width * mine.height else "differs")
        rows.append((t["file"], t["model"], best[0], best[1], verdict))

with open(os.path.join(out, "photos.tsv"), "w") as f:
    f.write("file\tmodel\tclosest_photo\tdiff_pixels\tverdict\n")
    for r in rows:
        f.write("\t".join("" if v is None else str(v) for v in r) + "\n")
counts = {}
for r in rows:
    counts[r[4]] = counts.get(r[4], 0) + 1
print(f"{len(rows)} programs with photos: {counts}")
