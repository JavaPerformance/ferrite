#!/usr/bin/env python3
"""Render Ferrite's desktop artwork and Windows icon. Run from any directory with Pillow."""
from pathlib import Path

from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent / "assets"
SIZES = (16, 32, 48, 64, 128, 256, 512, 1024)
STRIPES = ("#ff534d", "#ffd34a", "#4dd780", "#39cbea")
BACKGROUND = "#20232e"


def master():
    # Drawing in 1024-unit coordinates keeps the enamel tile, chamfered F
    # and four diagonal bands aligned at every export size.
    scale = 2
    side = 1024 * scale
    def points(pairs):
        return [(round(x * scale), round(y * scale)) for x, y in pairs]

    tile = Image.new("RGBA", (side, side), BACKGROUND)
    draw = ImageDraw.Draw(tile)
    for i, colour in enumerate(STRIPES):
        x = 461 + 94 * i
        draw.polygon(points([(x, 1024), (x + 94, 1024),
                             (x + 94 + 814, 0), (x + 814, 0)]), fill=colour)
    draw.polygon(points([(207, 213), (783, 213), (685, 342),
                         (350, 342), (350, 430), (603, 430),
                         (510, 552), (350, 552), (350, 765), (207, 765)]),
                 fill="#fff4df")
    bounds = (40 * scale, 40 * scale, 984 * scale - 1, 984 * scale - 1)
    alpha = Image.new("L", tile.size)
    ImageDraw.Draw(alpha).rounded_rectangle(bounds, radius=162 * scale, fill=255)
    draw.rounded_rectangle(bounds, radius=162 * scale, outline="#565964", width=4 * scale)
    tile.putalpha(alpha)
    return tile


if __name__ == "__main__":
    icon = master()
    for size in SIZES:
        icon.resize((size, size), Image.Resampling.LANCZOS).save(ASSETS / f"ferrite-{size}.png", optimize=True)
    (ASSETS / "ferrite.png").write_bytes((ASSETS / "ferrite-256.png").read_bytes())
    frames = [(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)]
    icon.resize((256, 256), Image.Resampling.LANCZOS).save(
        ASSETS / "ferrite.ico", sizes=frames,
        append_images=[icon.resize(size, Image.Resampling.LANCZOS) for size in frames[:-1]],
    )
