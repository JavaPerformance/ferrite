#!/usr/bin/env python3
"""Derive the PWA icons that need a full-bleed background from the original
Ferrite icon (tools/package/assets/ferrite-512.png):

* ferrite-maskable-512.png / -192.png: Android adaptive icons. The launcher
  crops them to a circle or squircle, so the artwork is scaled into the
  central safe zone (radius 40 %) and the background fills the square.
* apple-touch-icon.png (180x180): iOS rounds the corners itself and shows
  transparent pixels as black, so the background fills the square.

Output goes to ports/web/web/icons/ (committed; run again only if the icon
changes). Needs Pillow.
"""

import pathlib

from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
SRC = HERE.parent.parent.parent / "tools" / "package" / "assets" / "ferrite-512.png"
OUT = HERE.parent / "web" / "icons"
BG = (32, 35, 46, 255)


def full_bleed(icon: Image.Image) -> Image.Image:
    sq = Image.new("RGBA", icon.size, BG)
    sq.alpha_composite(icon)
    return sq


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    icon = Image.open(SRC).convert("RGBA")
    bleed = full_bleed(icon)
    for size in (512, 192):
        canvas = Image.new("RGBA", (512, 512), BG)
        inner = round(512 * 0.78)
        art = bleed.resize((inner, inner), Image.LANCZOS)
        off = (512 - inner) // 2
        canvas.alpha_composite(art, (off, off))
        canvas.resize((size, size), Image.LANCZOS).convert("RGB").save(OUT / f"ferrite-maskable-{size}.png", optimize=True)
    bleed.resize((180, 180), Image.LANCZOS).convert("RGB").save(OUT / "apple-touch-icon.png", optimize=True)


if __name__ == "__main__":
    main()
