#!/usr/bin/env python3
"""Build the three offline programming books from the Studio Help sources."""
import argparse
import os
from pathlib import Path
import re
import sys
import tempfile

import cairo

sys.dont_write_bytecode = True
import guide
import manual as pages


def chapter_pages(title, source):
    body = source.split("\n", 1)[1]
    chapter = pages.Chapter(title, pages.parse(body.strip()))
    lines = pages.lines_for(chapter.blocks, 11.4)
    capacity = pages.BODY_END - pages.BODY_TOP
    chapter.pages = pages.paginate(lines, capacity)
    # Spread a very short final page across the chapter at the original
    # type size. The bookmarks are built from these final page breaks.
    count = len(chapter.pages)
    if count > 1 and sum(map(pages.extent, chapter.pages[-1])) < 0.5 * capacity:
        low, high = 0.7 * capacity, capacity
        for _ in range(10):
            mid = (low + high) / 2
            candidate = pages.paginate(lines, mid)
            if len(candidate) <= count:
                high = mid
                chapter.pages = candidate
            else:
                low = mid
    return chapter


def headings(chapter):
    for offset, lines in enumerate(chapter.pages):
        for line in lines:
            if line.kind == "header" and line.line == 0:
                yield line.text, chapter.first + offset


def entry(ctx, label, number, left, top, width, size):
    height = pages.write(ctx, left, top, label, size, width=width - 34)
    pages.write(ctx, left + width - 28, top, str(number), size, bold=True, ink=pages.TEAL)
    pages.link(ctx, left, top, width, height + 3, number)
    return height + 4


def cover(ctx, title, artwork, caption, chapters):
    pages.rect(ctx, 0, 0, pages.W, pages.H, "#F1F5F2")
    pages.write(ctx, pages.LEFT, 48, "FERRITE   /   ZX SPECTRUM", 13, ink=pages.TEAL, bold=True)
    pages.write(ctx, pages.LEFT - 2, 104, title, 54, pages.SERIF, bold=True)
    pages.write(ctx, pages.LEFT, 192, "User and Reference Guide", 23)
    pages.illustration(ctx, "docs/programming/figures/" + artwork, caption, 266, 280)
    y = 599
    for chapter in chapters:
        y += entry(ctx, chapter.title, chapter.first, pages.LEFT, y, pages.WIDTH, 14) + 9
    pages.write(ctx, pages.LEFT, 802, "Ferrite Studio   /   English edition", 9, ink=pages.SOFT)


def contents(ctx, chapters, brand):
    pages.frame(ctx, 2, "CONTENTS", brand)
    pages.write(ctx, pages.LEFT, 56, "Contents", 30, pages.SERIF, bold=True)
    y = pages.BODY_TOP
    for chapter in chapters:
        if chapter.title == "Game Kit register reference":
            y += entry(ctx, "Register directory by module", chapter.first - 1,
                       pages.LEFT, y, pages.WIDTH, 13)
            y += entry(ctx, "Alphabetical routine index", chapter.first + len(chapter.pages),
                       pages.LEFT, y, pages.WIDTH, 13)
            continue
        pages.write(ctx, pages.LEFT, y, chapter.title, 14, ink=pages.TEAL, bold=True)
        y += 30
        for title, number in headings(chapter):
            y += entry(ctx, title, number, pages.LEFT + 6, y, pages.WIDTH - 6, 11.2)
        y += 12
    if y > pages.BODY_END:
        raise ValueError("Contents exceeded one page")


def directory(ctx, appendix, brand):
    number = appendix.first - 1
    pages.frame(ctx, number, "DIRECTORY", brand)
    pages.write(ctx, pages.LEFT, 56, "Register directory by module", 26, pages.SERIF, bold=True)
    pages.write(ctx, pages.LEFT, 108, "Find the assembly module, then look up the routine by its label.", 11)
    entries = list(headings(appendix))
    rows = (len(entries) + 1) // 2
    for i, (name, page) in enumerate(entries):
        col, row = divmod(i, rows)
        entry(ctx, name, page, pages.LEFT + col * 250, 148 + row * 24, 218, 11.4)
    if 148 + rows * 24 > pages.BODY_END:
        raise ValueError("Register directory exceeded one page")


def render(out, subject):
    _, artwork, caption = guide.SUBJECTS[subject]
    chapters = [chapter_pages(part.splitlines()[0][2:], part)
                for part in guide.programming_chapters(subject)]
    routine_names = set()
    if subject == "Game Kit":
        contracts = guide.contracts()
        routine_names = set(re.findall(r"^\*\*(\w+)\*\*$", contracts, re.M))
        chapters.append(chapter_pages("Game Kit register reference", contracts))
    next_page = 3
    for i, chapter in enumerate(chapters):
        if i == 2:
            next_page += 1  # module directory
        chapter.first = next_page
        next_page += len(chapter.pages)

    title = f"Ferrite {subject} User and Reference Guide"
    brand = "FERRITE  /  " + subject.upper()
    destination = out / ("Ferrite-" + subject.replace(" ", "-") + "-Guide.pdf")
    with tempfile.NamedTemporaryFile(dir=out, suffix=".pdf", delete=False) as scratch:
        filename = Path(scratch.name)
    try:
        surface = cairo.PDFSurface(str(filename), pages.W, pages.H)
        surface.set_metadata(cairo.PDF_METADATA_TITLE, title)
        surface.set_metadata(cairo.PDF_METADATA_AUTHOR, "Paul Anderson")
        ctx = cairo.Context(surface)
        cover(ctx, subject, artwork, caption, chapters)
        ctx.show_page()
        surface.add_outline(0, "Contents", "page=2", 0)
        contents(ctx, chapters, brand)
        ctx.show_page()
        for i, chapter in enumerate(chapters):
            if i == 2:
                surface.add_outline(0, "Register directory by module", f"page={chapter.first-1}", 0)
                directory(ctx, chapter, brand)
                ctx.show_page()
            parent = surface.add_outline(0, chapter.title, f"page={chapter.first}", 0)
            for heading, page in headings(chapter):
                surface.add_outline(parent, heading, f"page={page}", 0)
            for offset, lines in enumerate(chapter.pages):
                pages.draw_content(ctx, chapter, chapter.first + offset, lines, brand,
                                   "USER GUIDE" if i == 0 else "REFERENCE")
                ctx.show_page()
        if routine_names:
            appendix = chapters[-1]
            locations = {}
            for offset, lines in enumerate(appendix.pages):
                for line in lines:
                    if line.kind == "body" and line.text in routine_names:
                        locations.setdefault(line.text, appendix.first + offset)
            if locations.keys() != routine_names:
                raise ValueError(f"Missing routine definitions: {routine_names - locations.keys()}")
            entries = sorted(locations.items())
            parent = surface.add_outline(0, "Alphabetical routine index", f"page={next_page}", 0)
            for start in range(0, len(entries), 72):
                group = entries[start:start + 72]
                surface.add_outline(parent, f"{group[0][0]} – {group[-1][0]}", f"page={next_page}", 0)
                pages.draw_index(ctx, next_page, group, brand, "Alphabetical routine index")
                ctx.show_page()
                next_page += 1
        surface.finish()
        filename.chmod(0o644)
        os.replace(filename, destination)
        print(f"{destination} ({next_page - 1} pages)")
    finally:
        filename.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(exist_ok=True, parents=True)
    for subject in guide.SUBJECTS:
        render(args.output, subject)


if __name__ == "__main__":
    main()
