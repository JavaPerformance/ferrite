#!/usr/bin/env python3
"""U5.2: a copy of Swarm whose colours come from its colour plan.

Usage: make-swarm-copy.py REPO OUT. Copies REPO/games/kit and
REPO/games/swarm to OUT/kit and OUT/swarm (games/ is only read), applies
demo/swarm-plan.edits to the copy's main.c (every colour Swarm chose in
code then comes from colours.asm, the clash studio's plan file, assembled
with the game), adds colours.asm to its sources and writes the plan with
Swarm's own colours (demo/swarm-colours.asm). The tests make the same copy.
"""
import shutil, sys, pathlib

repo, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
demo = pathlib.Path(__file__).resolve().parent.parent / "demo"
ignore = shutil.ignore_patterns("build", "tests", "*.tap", "*.tzx")
for d in ("kit", "swarm"):
    shutil.rmtree(out / d, ignore_errors=True)
    shutil.copytree(repo / "games" / d, out / d, ignore=ignore)
dst = out / "swarm"

def edits(text):
    out, cur, mode = [], None, None
    for line in text.splitlines():
        if line == "@@ old":
            cur, mode = [[], []], 0
        elif line == "@@ new":
            mode = 1
        elif line == "@@ end":
            out.append(("\n".join(cur[0]) + "\n", "\n".join(cur[1]) + "\n"))
            mode = None
        elif mode is not None:
            cur[mode].append(line)
    return out

src = (dst / "main.c").read_text()
for old, new in edits((demo / "swarm-plan.edits").read_text()):
    assert src.count(old) == 1, old
    src = src.replace(old, new)
(dst / "main.c").write_text(src)
man = (dst / "ferrite-game.toml").read_text()
old = 'sources  = ["data.asm", "mirror.asm", "cold.asm"]'
assert old in man
(dst / "ferrite-game.toml").write_text(man.replace(old, 'sources  = ["data.asm", "mirror.asm", "cold.asm", "colours.asm"]'))
shutil.copy(demo / "swarm-colours.asm", dst / "colours.asm")
print(dst)
