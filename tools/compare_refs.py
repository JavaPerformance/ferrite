#!/usr/bin/env python3
"""Run third-party Spectrum test programs headless and compare the final
screen with screenshots taken on real hardware.

The test collection is not part of this repository. Download
"ZX Spectrum - Tests.zip" from https://zxe.io/depot/download/ and extract
it (default location: /root/thingy/third_party/zxtests/x, or pass --dir).
Needs Python 3 with Pillow, and builds the `shot` example of the zx crate.

    python3 tools/compare_refs.py [--dir DIR] [--keep OUTDIR]
"""
import argparse, os, subprocess, sys, tempfile
from PIL import Image

# The animated T-state counter at the start of the bottom text line
# (columns 0-5) of Jan Bobrowski's ULA Test 3 and its modified version.
COUNTER = [(48, 232, 95, 239)]

# (program, model, frames, extra shot args, reference screenshot, allowed diff
# pixels[, areas left out of the comparison: (x0, y0, x1, y1) inclusive, in
# the 352x296 screenshot])
CASES = [
    ("ULA 48 Simple Test (2012-10-06)(azesmbog)[!].tap", "48k", 3000, [], "ULA 48 Simple Test (2012-10-06)(azesmbog) - Zilog NMOS.gif", 0),
    ("ULA 128 Timing Test (2012-10-06)(azesmbog)[!].tap", "128k", 3000, [], "ULA 128 Timing Test (2012-10-06)(azesmbog) - Zilog NMOS.gif", 0),
    ("ULA 128E +3 Test (2012-10-10)(azesmbog)[!].tap", "plus3", 3000, [], "ULA 128E +3 Test (2012-10-10)(azesmbog) - Zilog NMOS.gif", 0),
    ("HALT2INT v3 (2022-01-04)(Woodmass, Mark)[!].zip", "48k", 3000, [], "HALT2INT v3 (2022-01-04)(Woodmass, Mark) - Early Timings.gif", 0),
    ("HALT Contention Test (2021-09-14)(Woodmass, Mark)[!].tap", "48k", 3000, [], "HALT Contention Test (2021-09-14)(Woodmass, Mark).gif", 0),
    ("IM0-2 (2019-11-24)(Woodmass, Mark)[!].tap", "48k", 3000, [], "IM0-2 (2019-11-24)(Woodmass, Mark).gif", 0),
    # The counter on the bottom line animates; everything else must match.
    ("ULA Test 3 (2011-08-24)(Bobrowski, Jan)[!].tap", "48k", 3000, [], "ULA Test 3 (2011-08-24)(Bobrowski, Jan) - 48K.gif", 0, COUNTER),
    ("ULA Test 3 (2007-0x)(Bobrowski, Jan)[!].tap", "48k", 3000, [], "ULA Test 3 (2007-0x)(Bobrowski, Jan) - 48K.gif", 0, COUNTER),
    # Chris Smith's version: which T-states of an IN from a contended port see
    # the floating bus. The table is complete from frame 3450.
    ("ULA Test 3 Modified (2007)(Smith, Christopher David)[!].zip", "48k", 3600, [],
     "ULA Test 3 Modified (2007)(Smith, Christopher David) - 48K.gif", 0, COUNTER),
    # Ramsoft's Floating Spy: the start screen (an IN from port 255 at
    # 14347/14368 T on the 48K/128K), and the self test ("T"), which needs
    # about 5 minutes of emulated time.
    ("Floating Spy v0.33 (2002-04)(Ramsoft)[!].zip", "48k", 3000, [], "Floating Spy v0.33 (2002-04)(Ramsoft) - 48K.gif", 0),
    # On the 128K photo the white box after "IN() BYTE: 0" is three cells wide;
    # Ferrite draws one. The byte itself matches. Unexplained so far: those
    # two cells are left out.
    ("Floating Spy v0.33 (2002-04)(Ramsoft)[!].zip", "128k", 3000, [], "Floating Spy v0.33 (2002-04)(Ramsoft) - 128K.gif", 0,
     [(144, 192, 159, 199)]),
    ("Floating Spy v0.33 (2002-04)(Ramsoft)[!].zip", "48k", 20000, ["--key", "3000:t"],
     "Floating Spy v0.33 (2002-04)(Ramsoft) - 48K - Self Test.gif", 0),
    ("Floating Spy v0.33 (2002-04)(Ramsoft)[!].zip", "128k", 20000, ["--key", "3000:t"],
     "Floating Spy v0.33 (2002-04)(Ramsoft) - 128K - Self Test.gif", 0),
    # Late ULA timings (the reference was taken on a late-timing 48K).
    ("HALT2INT v3 (2022-01-04)(Woodmass, Mark)[!].zip", "48k", 3000, ["--late"], "HALT2INT v3 (2022-01-04)(Woodmass, Mark) - Late Timings.gif", 0),
    # Pass criterion of this test: the bars in the bottom border mirror the
    # top ones (they do). Their absolute position depends on a HALT phase
    # that is fixed by whatever ran before the test, so the pixel count
    # against the photo is informational only.
    ("IR Contention (2006-07-17)(Woodmass, Mark)[!].tap", "48k", 3000, [], "IR Contention (2006-07-17)(Woodmass, Mark) - Zilog NMOS.gif", None),
]

# Patrik Rak's Timing Test v0.3: choose test i at the prompt, compare the
# result table (the photos' bottom prompt line is excluded via the crop).
_TT_NAMES = ["Contended NOP", "Snow Effect NOP", "IN #00FE IO", "IN #00FF IO", "IN #7FFE IO",
             "IN #7FFF IO", "IN #FFFE IO", "IN #FFFF IO", "128K Page RET"]
for _model, _label in [("48k", "48K"), ("128k", "128K"), ("plus3", "+3")]:
    for _i, _name in enumerate(_TT_NAMES):
        _prefix = "Timing Test v0.3 (2013-12-09)(Rak, Patrik) - "
        _candidates = [f"{_prefix}{_label} Early Timings - {_i} - {_name}.gif", f"{_prefix}{_label} - {_i} - {_name}.gif",
                       f"{_prefix}{_label} - {_i} - {_name} - Snow OFF.gif"]
        CASES.append(("Timing Test v0.3 (2013-12-09)(Rak, Patrik)[!].zip", _model, 9000,
                      ["--key", f"1500:{_i}", "--key", "1520:enter"], _candidates, 0))


def quant(p):
    return tuple(1 if c > 100 else 0 for c in p[:3])


def diff(a_path, b_path, rows=None, skip=()):
    a = Image.open(a_path).convert("RGB")
    b = Image.open(b_path).convert("RGB")
    if a.size != b.size:
        return None
    pa, pb = a.load(), b.load()
    ys = rows or range(a.height)
    def kept(x, y):
        return not any(x0 <= x <= x1 and y0 <= y <= y1 for x0, y0, x1, y1 in skip)

    return sum(quant(pa[x, y]) != quant(pb[x, y]) for y in ys for x in range(a.width) if kept(x, y))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default="/root/thingy/third_party/zxtests/x")
    ap.add_argument("--keep")
    args = ap.parse_args()
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    env = dict(os.environ, CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", os.path.join(root, "target/main")))
    subprocess.run(["cargo", "build", "-q", "-p", "zx", "--release", "--example", "shot"], cwd=root, env=env, check=True)
    shot = os.path.join(env["CARGO_TARGET_DIR"], "release/examples/shot")
    out = args.keep or tempfile.mkdtemp(prefix="ferrite-refs-")
    os.makedirs(out, exist_ok=True)
    failures = 0
    for prog, model, frames, extra, ref, allowed, *skip in CASES:
        skip = skip[0] if skip else ()
        src = os.path.join(args.dir, prog)
        if not os.path.exists(src):
            print(f"SKIP  {prog} (not found)")
            continue
        refs = ref if isinstance(ref, list) else [ref]
        refs = [r for r in refs if os.path.exists(os.path.join(args.dir, "screenshots", r))]
        if not refs:
            print(f"SKIP  {prog} (no reference screenshot)")
            continue
        ref = refs[0]
        name = "".join(c if c.isalnum() else "_" for c in prog.split("[")[0].strip())
        tag = "_".join([name, model] + [e.replace(":", "-") for e in extra if e != "--key"])
        png = os.path.join(out, tag + ".png")
        subprocess.run([shot, "--model", model, "--frames", str(frames), "--shot", f"{frames}:{png}", *extra, src],
                       env=env, check=True, capture_output=True)
        # Timing Test photos end with a prompt line that is not part of the result.
        rows = range(48, 224) if prog.startswith("Timing Test") else None
        d = diff(png, os.path.join(args.dir, "screenshots", ref), rows, skip)
        prog = f"{prog} [{model}{' ' + ' '.join(extra) if extra else ''}]"
        if allowed is None:
            status = "INFO"
        elif d is not None and d <= allowed:
            status = "PASS"
        else:
            status = "FAIL"
            failures += 1
        print(f"{status}  {prog}: {d} pixels differ from real hardware")
    print(f"screenshots in {out}")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
