#!/usr/bin/env python3
"""U5.1's demo files, all original art made here by code:
u51.zxa (a robot sprite in three frames with a walk, a tile set with
mirrored and repeated tiles, a hand-drawn font, a loading screen) and
sunset.png (a picture for the image converter). Usage: make-demo.py DIR"""
import math, struct, sys, zlib, os

out = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__))

# ---- sprites: a small robot, three walking frames (16x16)
robot = [
    "     ######     ",
    "    #......#    ",
    "    #.#..#.#    ",
    "    #......#    ",
    "     ######     ",
    "      #..#      ",
    "   ##########   ",
    "  #..........#  ",
    "  #.##....##.#  ",
    "  #..........#  ",
    "   ##########   ",
    "     #....#     ",
]
legs = [
    ["     ##  ##     ", "     ##  ##     ", "    ###  ###    ", "                "],
    ["    ##    ##    ", "   ##      ##   ", "  ###      ###  ", "                "],
    ["      ####      ", "      #  #      ", "     ##  ##     ", "                "],
]
lines = ["# U5.1's demo (made by make-demo.py): original art.", "format 2", "target 48k", ""]
for k, l in zip("abc", legs):
    lines.append(f"image robot_{k} 16 16 hot 8 8 box -6 -7 12 15 shifts 8 outline")
    lines += [f"|{r}|" for r in robot + l]
lines += ["", "anim walk fps 25", "show robot_a 4", "show robot_b 4", "show robot_c 4", "loop 0", ""]

# ---- tiles: bricks, the brick mirrored, grass twice, a stone and it upside down
brick = ["########", "#...#...", "#...#...", "########", "..#...#.", "..#...#.", "..#...#.", "########"]
grass = ["........", "..#..#..", ".#.##.#.", "#.#..#.#", "########", "#.#.#.#.", ".#.#.#.#", "########"]
stone = ["..####..", ".#....#.", "#..##..#", "#.#..#.#", "#......#", "#......#", ".##..##.", "...##..."]
def mirror(t): return [r[::-1] for r in t]
tiles = [(brick, 0x16), (mirror(brick), 0x16), (grass, 0x20), (grass, 0x20), (stone, 0x07), (stone[::-1], 0x07)]
lines.append("tiles walls 8 8")
for t, a in tiles:
    lines.append("tile flags solid")
    lines += [f"|{r}|" for r in t]
    lines += ["attrs 8", f": {a:02x}"]
lines.append("")

# ---- a font: hand-drawn capitals and digits (blocky, 6 wide)
glyphs = {
    "A": ["..##..", ".#..#.", "#....#", "######", "#....#", "#....#", "#....#"],
    "B": ["#####.", "#....#", "#####.", "#....#", "#....#", "#....#", "#####."],
    "C": [".####.", "#....#", "#.....", "#.....", "#.....", "#....#", ".####."],
    "D": ["####..", "#...#.", "#....#", "#....#", "#....#", "#...#.", "####.."],
    "E": ["######", "#.....", "#####.", "#.....", "#.....", "#.....", "######"],
    "F": ["######", "#.....", "#####.", "#.....", "#.....", "#.....", "#....."],
    "H": ["#....#", "#....#", "######", "#....#", "#....#", "#....#", "#....#"],
    "I": ["..##..", "..##..", "..##..", "..##..", "..##..", "..##..", "..##.."],
    "K": ["#...#.", "#..#..", "###...", "#..#..", "#...#.", "#....#", "#....#"],
    "L": ["#.....", "#.....", "#.....", "#.....", "#.....", "#.....", "######"],
    "N": ["#....#", "##...#", "#.#..#", "#..#.#", "#...##", "#....#", "#....#"],
    "O": [".####.", "#....#", "#....#", "#....#", "#....#", "#....#", ".####."],
    "P": ["#####.", "#....#", "#....#", "#####.", "#.....", "#.....", "#....."],
    "Q": [".####.", "#....#", "#....#", "#....#", "#..#.#", "#...#.", ".###.#"],
    "R": ["#####.", "#....#", "#....#", "#####.", "#..#..", "#...#.", "#....#"],
    "S": [".#####", "#.....", ".####.", ".....#", ".....#", "#....#", ".####."],
    "T": ["######", "..##..", "..##..", "..##..", "..##..", "..##..", "..##.."],
    "U": ["#....#", "#....#", "#....#", "#....#", "#....#", "#....#", ".####."],
    "W": ["#....#", "#....#", "#....#", "#.##.#", "#.##.#", "##..##", "#....#"],
    "X": ["#....#", ".#..#.", "..##..", "..##..", ".#..#.", "#....#", "#....#"],
    "Y": ["#....#", ".#..#.", "..##..", "..##..", "..##..", "..##..", "..##.."],
    "0": [".####.", "#...##", "#..#.#", "#.#..#", "##...#", "#....#", ".####."],
    "1": ["..##..", ".###..", "..##..", "..##..", "..##..", "..##..", ".####."],
    "2": [".####.", "#....#", ".....#", "..###.", ".#....", "#.....", "######"],
    "3": ["#####.", ".....#", "..###.", ".....#", ".....#", "#....#", ".####."],
    ".": ["......", "......", "......", "......", "......", "..##..", "..##.."],
    "!": ["..##..", "..##..", "..##..", "..##..", "......", "..##..", "..##.."],
}
font = {}
lines.append("font title first 32 count 96")
for ch in sorted(glyphs, key=ord):
    rows = [".." + r[:6] for r in glyphs[ch]] + ["........"]
    rows = [r[:8].ljust(8, ".") for r in rows]
    font[ch] = [int(r.replace("#", "1").replace(".", "0"), 2) for r in rows]
    lines.append(f"glyph {ord(ch)}")
    lines += [f"|{r}|" for r in rows]
lines.append("")

# ---- the loading screen: a sky, a sun, hills, the name in the font x2
W, H = 256, 192
px = [[0] * W for _ in range(H)]
attrs = [[0] * 32 for _ in range(24)]
for y in range(H):
    for x in range(W):
        cr = y // 8
        if cr < 13:
            # Sky: stars thinning downwards.
            on = ((x * 37 + y * 101) % 97) < max(0, 3 - cr // 4) and ((x ^ y) & 3) == 0
            dx, dy = x - 176, y - 58
            if dx * dx + dy * dy < 24 * 24:
                on = (x + y) % 2 == 0 if dx * dx + dy * dy > 20 * 20 else True
            px[y][x] = 1 if on else 0
        else:
            hill = 112 + 10 * math.sin(x / 23.0) + 6 * math.sin(x / 9.0 + 1)
            px[y][x] = 1 if y > hill and ((x + y) % 3 == 0 or y > hill + 30) else 0
for r in range(24):
    for c in range(32):
        if r < 13:
            a = (1 << 3) | 5 | 0x40 if r < 6 else (1 << 3) | 7
            if 4 <= r <= 10 and 18 <= c <= 25:
                a = (1 << 3) | 6 | 0x40  # yellow sun on blue
        else:
            a = (0 << 3) | 4 | (0x40 if r < 17 else 0)
        attrs[r][c] = a
# The name, twice the size, on rows 19-20.
text = "FERRITE"
x0 = (W - len(text) * 16) // 2
for i, ch in enumerate(text):
    g = font[ch]
    for y in range(8):
        for x in range(8):
            if g[y] & (0x80 >> x):
                for dy in range(2):
                    for dx in range(2):
                        px[152 + y * 2 + dy][x0 + i * 16 + x * 2 + dx] = 1
for c in range(32):
    for r in (19, 20):
        attrs[r][c] = (0 << 3) | 7 | 0x40
    attrs[22][c] = (2 << 3) | 6
lines.append("screen loading standard")
for y in range(H):
    lines.append("|" + "".join("#" if v else "." for v in px[y]) + "|")
lines.append("attrs 8")
for r in range(24):
    lines.append(": " + " ".join(f"{a:02x}" for a in attrs[r]))
lines.append("")
open(os.path.join(out, "u51.zxa"), "w").write("\n".join(lines))

# ---- sunset.png: a picture for the converter (gradients, a sun, hills)
PW, PH = 640, 480
rows = []
for y in range(PH):
    row = bytearray([0])
    for x in range(PW):
        t = y / PH
        r, g, b = int(40 + 200 * t), int(30 + 110 * t), int(120 - 60 * t)
        dx, dy = x - 420, y - 220
        d = math.hypot(dx, dy)
        if d < 70:
            r, g, b = 255, int(200 - d), 40
        elif d < 110:
            k = (110 - d) / 40
            r, g, b = int(r + (255 - r) * k * 0.6), int(g + (160 - g) * k * 0.6), b
        hill = 330 + 30 * math.sin(x / 60.0) + 12 * math.sin(x / 17.0)
        if y > hill:
            s = (y - hill) / (PH - hill + 1)
            r, g, b = int(20 + 40 * s), int(90 + 60 * (1 - s)), int(30)
        row += bytes([max(0, min(255, r)), max(0, min(255, g)), max(0, min(255, b))])
    rows.append(bytes(row))
def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", PW, PH, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(os.path.join(out, "sunset.png"), "wb").write(png)
print("wrote u51.zxa and sunset.png to", out)
