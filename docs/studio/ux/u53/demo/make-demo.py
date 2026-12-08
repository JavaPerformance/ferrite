#!/usr/bin/env python3
"""U5.3's demo file, all original art made here by code: u53.zxa holds
a moth drone (four wing frames) that arrives along a drawn motion path
in a mirrored formation, a small walker with its named sequences (idle,
walk, jump, attack, die) on keyframe tracks, and a cut-out rig (head,
torso, arms, legs on pivots) with walk poses. Usage: make-demo.py [DIR]"""
import math, os, sys

out = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__))

def blank(w=16, h=16):
    return [[" "] * w for _ in range(h)]

def rows(g):
    return ["|" + "".join(r) + "|" for r in g]

def tri(g, a, b, c, ch="#"):
    (ax, ay), (bx, by), (cx, cy) = a, b, c
    def side(px, py, x0, y0, x1, y1):
        return (px - x1) * (y0 - y1) - (x0 - x1) * (py - y1)
    for y in range(len(g)):
        for x in range(len(g[0])):
            px, py = x + 0.5, y + 0.5
            d1, d2, d3 = side(px, py, ax, ay, bx, by), side(px, py, bx, by, cx, cy), side(px, py, cx, cy, ax, ay)
            neg = d1 < 0 or d2 < 0 or d3 < 0
            pos = d1 > 0 or d2 > 0 or d3 > 0
            if not (neg and pos):
                g[y][x] = ch

def outline(g):
    """Ink round the paper: a paper pixel next to transparency becomes ink."""
    h, w = len(g), len(g[0])
    out = [r[:] for r in g]
    for y in range(h):
        for x in range(w):
            if g[y][x] == ".":
                for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, ny = x + dx, y + dy
                    if not (0 <= nx < w and 0 <= ny < h) or g[ny][nx] == " ":
                        out[y][x] = "#"
    return out

# ---- the moth drone: a body and two wings at four heights
moth = []
for tip in (1, 5, 10, 5):
    g = blank()
    for (sx, tx) in ((6.5, 0.0), (9.5, 16.0)):
        tri(g, (sx, 4.0), (tx, tip), (sx, 10.0), ".")
        tri(g, (sx, 10.0), (tx, tip), (tx + (1.5 if tx == 0 else -1.5), tip + 4.5), ".")
    for y in range(3, 13):
        for x in range(6, 10):
            g[y][x] = "."
    g = outline(g)
    g[4][7] = g[4][8] = "#"     # eyes
    g[2][6] = g[2][9] = "#"     # feelers
    g[1][5] = g[1][10] = "#"
    moth.append(g)

# ---- the walker: head, body, four leg poses
top = [
    "      ####      ",
    "     #....#     ",
    "     #.#.##     ",
    "     #....#     ",
    "      ####      ",
    "    ########    ",
    "   #........#   ",
    "   #.#....#.#   ",
    "   ##......##   ",
    "    #......#    ",
    "     ######     ",
]
legs = [
    ["     #.##.#     ", "     #.##.#     ", "     #.##.#     ", "    ##.##.##    ", "    ###  ###    "],
    ["    #.#  #.#    ", "   #.#    #.#   ", "   #.#    #.#   ", "  ##.#    #.##  ", "  ###      ###  "],
    ["     #.##.#     ", "      #..#      ", "      #..#      ", "     ##..##     ", "     ######     "],
    ["    #.#  #.#    ", "    #.#  #.#    ", "   #.#    #.#   ", "  ##.#    #.##  ", "  ###      ###  "],
]
kid = [[list(r) for r in top + l] for l in legs]
crouch = [list(" " * 16)] + [list(r) for r in top[:4]] + [list("    ##########  ")] + [list(r) for r in top[6:]] + [list(r) for r in legs[2][1:]] + [list("                ")]
kid.append(crouch[:16])

lines = ["# U5.3's demo (made by make-demo.py): original art.", "format 2", "target 48k", ""]
for i, g in enumerate(moth):
    lines.append(f"image moth_{i} 16 16 hot 8 8 box -6 -6 12 12 shifts 8 outline")
    lines += rows(g)
for i, g in enumerate(kid):
    lines.append(f"image kid_{i} 16 16 hot 8 15 box -5 -15 10 15 shifts 8 outline")
    lines += rows(g)
lines += [""]

# ---- sequences on keyframe tracks
lines += [
    "anim moth_fly fps 50", "show moth_0 3", "show moth_1 3", "show moth_2 3", "show moth_1 3", "loop 0",
    "track swoop path",
    "track tint colour", "key 0 13 hold", "key 60 14 hold", "key 120 15 hold",
    "",
    "anim kid_idle fps 25", "show kid_0 12", "show kid_2 12", "loop 0",
    "track breathe y", "key 0 0 inout", "key 12 -1 inout", "key 23 0 hold",
    "",
    "anim kid_walk fps 25", "show kid_0 4", "show kid_1 4", "show kid_2 4", "show kid_3 4", "loop 0",
    "track step x", "key 0 0 linear", "key 15 30 linear",
    "track bob y", "key 0 0 out", "key 4 -1 in", "key 8 0 out", "key 12 -1 in", "key 15 0 linear",
    "",
    "anim kid_jump fps 25", "show kid_4 4", "show kid_2 24", "show kid_4 4", "stop",
    "track arc y", "key 0 0 out", "key 16 -24 in", "key 31 0 hold",
    "track drift x", "key 0 0 cubic 42 0 58 100", "key 31 20 hold",
    "",
    "anim kid_attack fps 25", "show kid_0 3", "show kid_1 3", "show kid_4 6", "stop",
    "track lunge x", "key 0 0 cubic 20 0 30 100", "key 6 4 inout", "key 11 0 hold",
    "",
    "anim kid_die fps 25", "show kid_4 16", "hide",
    "track blink visible", "key 0 1 hold", "key 2 0 hold", "key 4 1 hold", "key 6 0 hold", "key 8 1 hold", "key 10 0 hold", "key 12 1 hold", "key 14 0 hold",
    "track fade colour", "key 0 7 hold", "key 8 2 hold",
    "",
]

# ---- the motion path: an S-swoop from beyond the left edge, then home;
# eight drones, every other one on the mirror (the right edge)
lines += [
    "path swoop",
    "~ node -12 24 out 70 10",
    "~ node 96 132 in -40 -20 out 40 20",
    "~ node 176 112 in 0 40 out 0 -40",
    "~ node 120 56 in 40 0",
    "~ speed 0 3",
    "~ speed 60 2",
    "~ speed 100 1.25",
    "~ tolerance 0.2",
    "~ end home 56",
    "~ formation 8 spacing 6 mirror type 1",
    "",
]

# ---- a cut-out rig: parts as small pictures with pivots, poses as angles
part = {
    "head": ["..####..", ".#....#.", "#.#..#.#", "#......#", "#..##..#", ".#....#.", "..####..", "...##..."],
    "torso": ["..####..", ".######.", "########", "##.##.##", "########", ".######.", ".######.", "..####.."],
    "arm": ["##", "##", "##", "##", "##", "##"],
    "leg": ["###", "###", "###", "###", "###", "####"],
}
lines += ["rig bot"]
lines += ["~ size 24 24 origin 12 15"]
for name, pix in part.items():
    lines.append(f"~ part {name} {len(pix[0])} {len(pix)}")
    lines += ["~ | " + r for r in pix]
lines += [
    "~ bone torso torso pivot 4 7 at 0 0",
    "~ bone head head pivot 4 7 at 0 -7 parent torso",
    "~ bone arm_l arm pivot 1 0 at -4 -5 parent torso",
    "~ bone arm_r arm pivot 0 0 at 4 -5 parent torso",
    "~ bone leg_l leg pivot 1 0 at -2 0 parent torso",
    "~ bone leg_r leg pivot 1 0 at 2 0 parent torso",
    "~ pose 0 arm_l 30 arm_r -30 leg_l -25 leg_r 25 head 0",
    "~ pose 4 arm_l 0 arm_r 0 leg_l 0 leg_r 0 head 5",
    "~ pose 8 arm_l -30 arm_r 30 leg_l 25 leg_r -25 head 0",
    "~ pose 12 arm_l 0 arm_r 0 leg_l 0 leg_r 0 head -5",
    "~ cycle 16",
    "",
]

with open(os.path.join(out, "u53.zxa"), "w") as f:
    f.write("\n".join(lines))
print("wrote", os.path.join(out, "u53.zxa"))
