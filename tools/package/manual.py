#!/usr/bin/env python3
"""Typeset Ferrite's offline English print manual. Run with --help for dependencies."""
import argparse
from dataclasses import dataclass, field
from functools import lru_cache
from html import escape, unescape
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import cairo
import gi
gi.require_version("Pango", "1.0")
gi.require_version("PangoCairo", "1.0")
from gi.repository import Pango, PangoCairo
from PIL import Image

sys.dont_write_bytecode = True
import guide

ROOT = guide.ROOT
W, H = 595.28, 841.89  # A4 in PDF points
LEFT, WIDTH = 51, 491
BODY_TOP, BODY_END = 108, 787
TEAL, INK, SOFT, RULE, PAPER = "#17616B", "#18272C", "#465A62", "#BDD1D0", "#F2F7F6"
SANS, SERIF, MONO = "DejaVu Sans", "Old Standard TT", "DejaVu Sans Mono"
MEASURE = cairo.Context(cairo.RecordingSurface(cairo.CONTENT_COLOR_ALPHA, None))


@dataclass
class Block:
    kind: str
    text: str
    extra: str = ""


@dataclass
class Line:
    kind: str
    text: str
    layout: object
    line: int
    height: float
    inset: float
    gap: float = 0
    end: float = 0


@dataclass
class Chapter:
    title: str
    blocks: list
    workshop: bool = False
    pages: list = field(default_factory=list)
    first: int = 0


def color(ctx, value):
    ctx.set_source_rgb(*(int(value[i:i+2], 16) / 255 for i in (1, 3, 5)))


def rect(ctx, x, y, w, h, ink):
    color(ctx, ink)
    ctx.rectangle(x, y, w, h)
    ctx.fill()


def layout(markup, font, size, width=WIDTH, bold=False, italics=False):
    l = PangoCairo.create_layout(MEASURE)
    desc = Pango.FontDescription()
    desc.set_family(font)
    desc.set_weight(Pango.Weight.BOLD if bold else Pango.Weight.NORMAL)
    if italics:
        desc.set_style(Pango.Style.ITALIC)
    desc.set_absolute_size(size * Pango.SCALE)
    l.set_font_description(desc)
    l.set_width(round(width * Pango.SCALE))
    l.set_wrap(Pango.WrapMode.WORD_CHAR)
    l.set_markup(markup, -1)
    return l


def write(ctx, x, y, text, size=11, font=SANS, ink=INK, width=WIDTH, bold=False):
    l = layout(escape(text), font, size, width, bold)
    ctx.move_to(x, y)
    color(ctx, ink)
    PangoCairo.show_layout(ctx, l)
    return l.get_size()[1] / Pango.SCALE


def inline(nodes):
    parts = []
    for n in nodes:
        t, c = n["t"], n.get("c")
        if t == "Str":
            parts.append(escape(c))
        elif t in ("Space", "SoftBreak", "LineBreak"):
            parts.append(" ")
        elif t == "Code":
            parts.append('<span font_family="DejaVu Sans Mono" font_size="88%">' + escape(c[1]) + '</span>')
        elif t in ("Strong", "Emph", "Strikeout"):
            tag = {"Strong": "b", "Emph": "i", "Strikeout": "s"}[t]
            parts.append(f"<{tag}>{inline(c)}</{tag}>")
        elif t in ("Link", "Image", "Span"):
            parts.append(inline(c[1]))
        elif t == "Quoted":
            parts.append("“" + inline(c[1]) + "”")
        elif t in ("RawInline", "Math"):
            parts.append(escape(re.sub(r'<[^>]+>', ' ', c[1])))
        elif t == "Superscript":
            parts.append('<sup>' + inline(c) + '</sup>')
        elif t == "Subscript":
            parts.append('<sub>' + inline(c) + '</sub>')
        else:
            raise ValueError(f"Unsupported inline {t}: {c}")
    return "".join(parts)


def plain(markup):
    return unescape(re.sub(r"<[^>]+>", "", markup))


def blocks(nodes):
    result = []
    for node in nodes:
        t, c = node["t"], node.get("c")
        if t in ("Plain", "Para"):
            if len(c) == 1 and c[0]["t"] == "Image":
                img = c[0]["c"]
                result.append(Block("image", plain(inline(img[1])), img[2][0]))
            elif c:
                result.append(Block("body", inline(c)))
        elif t == "Header":
            result.append(Block("header", inline(c[2])))
        elif t in ("CodeBlock", "RawBlock"):
            for line in c[1].expandtabs(4).splitlines():
                result.append(Block("code", escape(line) or " "))
        elif t in ("OrderedList", "BulletList"):
            items = c[1] if t == "OrderedList" else c
            for i, item in enumerate(items):
                content = blocks(item)
                if content and content[0].kind == "body":
                    content[0].text = (f"<b>{i + c[0][0]}.</b>  " if t == "OrderedList" else "•  ") + content[0].text
                result.extend(content)
        elif t == "Table":
            def cells(row):
                return [" ".join(b.text for b in blocks(cell[4])) for cell in row[1]]
            heads = cells(c[3][1][0]) if c[3][1] else []
            if heads:
                result.append(Block("legend", "   ·   ".join(heads)))
            rows = [row for body in c[4] for row in body[2] + body[3]]
            for row in rows:
                values = cells(row)
                if len(values) == 1:
                    result.append(Block("table", values[0]))
                    continue
                # Stacked records keep full prose and code legible on a printed page.
                # Two-column lookups retain the value paired with its row heading.
                fields = [(heads[i] + "  " if len(values) > 2 and i < len(heads) else "") + value
                          for i, value in enumerate(values[1:], 1) if value]
                result.append(Block("table", "<b>" + values[0] + "</b>    " + "   ·   ".join(fields)))
        elif t == "BlockQuote":
            result.extend(blocks(c))
        elif t == "Div":
            result.extend(blocks(c[1]))
        elif t == "Figure":
            result.extend(blocks(c[2]))
        elif t == "HorizontalRule":
            pass
        else:
            raise ValueError(f"Unsupported block {t}")
    return result


def parse(md, image_dir=Path()):
    doc = subprocess.check_output(["pandoc", "-f", "gfm", "-t", "json"], input=md.encode())
    parsed = blocks(json.loads(doc)["blocks"])
    for block in parsed:
        if block.kind == "image":
            block.extra = str(image_dir / block.extra)
    return parsed


def source(path, start="", stop=""):
    txt = (ROOT / path).read_text()
    if start:
        i = txt.index(start)
        txt = txt[i:]
    if stop:
        txt = txt[:txt.index(stop)]
    return txt


def sources():
    workshops = ROOT / "docs/manual/workshops.md"
    ws = workshops.read_text()
    book = []
    for section in re.split(r"^## ", ws, flags=re.M)[1:]:
        title, body = section.split("\n", 1)
        book.append(Chapter(title.strip(), parse(body, workshops.parent), True))
    def add(title, text):
        text = re.sub(r"/root/thingy/ferrite", "path/to/ferrite", text)
        text = re.sub(r"\(The game tapes are read from [^)]*\)", "", text)
        book.append(Chapter(title, parse(text.strip())))
    add("Programming a first game", guide.chapter(*guide.CHAPTERS[0]).split("\n", 1)[1].split("## Reference chapters")[0])
    add("Keyboard and machine settings", source("crates/ferrite/README.md", "## Keys", "## Command line"))
    add("Setting up the picture", source("docs/studio/DISPLAY-GUIDE.md", "## 1. Start").replace("###", "##"))
    add("Z80 assembly language", guide.chapter(*guide.CHAPTERS[1]).split("\n", 1)[1])
    add("Compiling C and BASIC", source("docs/manual/compiler.md").split("\n", 1)[1]
        + "\n" + source("crates/zxc-c/README.md", "### Built-in headers", "## IR conventions"))
    add("Building tapes and banked projects", source("crates/zx-pack/README.md", "## Tape builder", "## Tests"))
    kit = source("games/kit/README.md", "## Routine contracts", "## Tests")
    timings = kit.index("Where a ship in view goes")
    next_topic = kit.index("### Per-object update rates", timings)
    kit = kit[:timings] + kit[next_topic:]
    kit = re.sub(r" \(K3\nfix:.*?as many spins as a Pentagon.\)", "", kit, flags=re.S)
    div = kit.index("## Frame pace")
    add("Game Kit • screens, actors and input", kit[:div])
    add("Game Kit • timing, banks and rooms", kit[div:])
    add("Graphics formats and conversion", source("crates/zx-gfx/README.md", "## API", "## Performance"))
    add("AY modules, instruments and playback", guide.chapter(*guide.CHAPTERS[8]).split("\n", 1)[1])
    add("Making music on the 48K beeper", source("docs/manual/beeper.md").split("\n",1)[1]
        + "\n" + source("docs/kit/BEEPER.md", "### Converter:", "### Studio:"))
    add("Building a room and a road", guide.chapter(*guide.CHAPTERS[10]) + "\n# Tideway\n"
        + source("games/tideway/README.md", "## Play", "## Sound")
        + "\n## Giving vehicles a voice\n"
        + source("games/tideway/README.md", "**The 128K: the AY", "The rate holds:"))
    dap = source("docs/studio/DAP.md", "## Launch options", "## Tests")
    dap = dap.replace("(`editors/`, U7.5)", "(`editors/`)").replace(" (M8.1, zxc)", "").replace(" (M5's rule)", "")
    add("Source-level debugging", "Run `ferrite --dap` to launch a source debugger from your editor. "
        "Each adapter has its own emulated machine. Launch the project or supply a program with its matching .fdbg file.\n\n" + dap)
    add("Memory and routine tests", "\n\n".join(guide.chapter(*guide.CHAPTERS[i]) for i in (14,15)))
    for lang, path in (("Assembly", "demo/main.asm"), ("C", "demo-c/main.c"), ("BASIC", "demo-bas/main.bas")):
        filename = "games/kit/" + path
        add(f"The playable example in {lang}", f"The complete entry source is `{filename}`. Build the template to generate its includes. Compare the main loop, sprite calls, input and the frame wait with the other two editions.\n\n```\n" + (ROOT/filename).read_text() + "\n```")
    contracts = guide.contracts().split("\n## ")
    modules = dict(s.split("\n", 1) for s in contracts[1:])
    groups = [
        ("Core, frames and input", "core frame input input2 sched util"),
        ("Drawing and the screen", "screen bg pixel sprites sprite_frames stamp"),
        ("Actors, collision and rooms", "actor collide plat map scroll camera"),
        ("Sound, banks and storage", "sound ay48 tsound drums beep2 b2slice bank bankres save"),
        ("Worlds and interfaces", "front hiscore scene script ui world road wire maths"),
    ]
    for title, names in groups:
        add(title, "\n\n".join("## " + name + "\n" + modules[name] for name in names.split()))
    return book


def lines_for(blocks_, body_size):
    seq = []
    for block in blocks_:
        kind, text = block.kind, block.text
        if kind == "image":
            seq.append(Line("image", text, block.extra, 0, 216, 0, 5, 9))
            continue
        props = {
            "body": (SANS, body_size, 0, 4.9, 0, False),
            "header": (SANS, body_size + 3.4, 0, 7.3, 2.4, True),
            "code": (MONO, body_size * 0.85, 8, 0, 0, False),
            "table": (SANS, body_size * 0.95, 8, 3.2, 1.0, False),
            "legend": (SANS, body_size * 0.93, 8, 4, 2, True),
        }
        font, sz, inset, gap, end, bold = props[kind]
        l = layout(text, font, sz, WIDTH - inset * 2, bold)
        for i in range(l.get_line_count()):
            ln = l.get_line_readonly(i)
            if kind == "code":
                height = max(sz * 1.38, ln.get_extents()[1].height / Pango.SCALE)
            else:
                height = max(sz * 1.43, ln.get_extents()[1].height / Pango.SCALE)
            seq.append(Line(kind, plain(text) if i == 0 else "", l, i, height, inset,
                            gap if i == 0 else 0, end if i == l.get_line_count()-1 else 0))
    return seq


def extent(line):
    return line.gap + line.height + line.end


def paginate(seq, capacity):
    pages = []
    i = 0
    while i < len(seq):
        start = i
        used = 0
        while i < len(seq) and used + extent(seq[i]) <= capacity:
            used += extent(seq[i])
            i += 1
        if i == start:
            raise ValueError(f"A block is too tall for the page: {seq[i].text}")
        # Carry a dangling heading, or the single first line of a paragraph.
        if i < len(seq) and i > start+1 and seq[i-1].kind in ("header","legend"):
            while i > start+1 and seq[i-1].kind in ("header","legend"):
                i -= 1
        elif i < len(seq) and i > start+1 and seq[i-1].kind == "body" and seq[i-1].line == 0 and seq[i].line == 1:
            i -= 1
            while i > start+1 and seq[i-1].kind == "header":
                i -= 1
        pages.append(seq[start:i])
    return pages


def compose(chapters, expected, size):
    work = [c for c in chapters if c.workshop]
    refs = [c for c in chapters if not c.workshop]
    for c in work:
        c.pages = paginate(lines_for(c.blocks, 11.5), BODY_END - BODY_TOP)
        if len(c.pages) != 1:
            raise ValueError(f"Workshop overflows: {c.title}")
    seqs = [lines_for(c.blocks, size) for c in refs]
    available = expected - len(work)
    upper, lower = BODY_END - BODY_TOP, 445.0
    def count(cap):
        return sum(len(paginate(s, cap)) for s in seqs)
    if not count(upper) <= available <= count(lower):
        raise ValueError(f"Reference page target {available} outside {count(upper)}..{count(lower)} at {size} pt")
    # Adjust breaks, never insert empty pages. Keep complete chapters and
    # the full source listings while giving short last pages room to breathe.
    for _ in range(15):
        mid = (upper + lower) / 2
        if count(mid) <= available:
            upper = mid
        else:
            lower = mid
    caps = [upper] * len(refs)
    totals = [len(paginate(s, upper)) for s in seqs]
    for j, s in enumerate(seqs):
        if sum(totals) == available: break
        alt = len(paginate(s, lower))
        if alt == totals[j] + 1:
            totals[j], caps[j] = alt, lower
    if sum(totals) != available:
        raise ValueError("Could not paginate the complete chapters at the chosen size")
    for c, seq, cap, num in zip(refs, seqs, caps, totals):
        # Balance the chapter at the smallest possible common page height.
        lo, hi = 50, cap
        for _ in range(13):
            mid = (lo + hi)/2
            if len(paginate(seq, mid)) > num: lo = mid
            else: hi = mid
        c.pages = paginate(seq, min(cap, hi+1))
    page = 4
    for c in chapters:
        c.first = page
        page += len(c.pages)
    return page


@lru_cache(maxsize=32)
def photo(path):
    with Image.open(ROOT / path) as im:
        im = im.convert("RGB")
        im.thumbnail((1450, 980), Image.Resampling.LANCZOS)
        buf = io.BytesIO()
        im.save(buf, format="PNG")
    buf.seek(0)
    return cairo.ImageSurface.create_from_png(buf)


def illustration(ctx, path, caption, top, height):
    source_ = photo(path)
    w, h = source_.get_width(), source_.get_height()
    scale = min((WIDTH-10)/w, (height-32)/h)
    x = LEFT+(WIDTH-w*scale)/2
    rect(ctx, LEFT, top, WIDTH, h*scale+8, PAPER)
    ctx.save()
    ctx.translate(x, top+4)
    ctx.scale(scale, scale)
    ctx.set_source_surface(source_)
    ctx.paint()
    ctx.restore()
    write(ctx, LEFT, top+h*scale+12, caption, 8.8, ink=SOFT)


def frame(ctx, number, section, publication="FERRITE  /  STUDIO MANUAL"):
    rect(ctx, LEFT, 42, WIDTH, .8, RULE)
    write(ctx, LEFT, 25, publication, 9, ink=TEAL, bold=True)
    write(ctx, 425, 25, section, 9, ink=SOFT, width=120)
    rect(ctx, LEFT, 799, WIDTH, .6, RULE)
    write(ctx, LEFT, 807, "ZX Spectrum   /   English edition", 8.2, ink=SOFT)
    write(ctx, 510, 805, str(number), 10.5, ink=TEAL, bold=True)


def draw_content(ctx, c, number, seq, publication="FERRITE  /  STUDIO MANUAL", section=None):
    frame(ctx, number, section or ("WORKSHOP" if c.workshop else "REFERENCE"), publication)
    height = write(ctx, LEFT, 53, c.title, 23, font=SERIF, bold=True)
    if height > 53:
        raise ValueError(f"Title too tall: {c.title}")
    y = BODY_TOP
    for ln in seq:
        y += ln.gap
        if ln.kind == "image":
            illustration(ctx, ln.layout, ln.text, y, ln.height)
        else:
            if ln.kind in ("code","table","legend"):
                rect(ctx, LEFT, y, WIDTH, ln.height+.2, PAPER if ln.kind != "legend" else "#D9E9E7")
            color(ctx, TEAL if ln.kind in ("header","legend") else INK)
            line = ln.layout.get_line_readonly(ln.line)
            ext = line.get_extents()[1]
            ctx.move_to(LEFT+ln.inset, y-ext.y/Pango.SCALE)
            PangoCairo.show_layout_line(ctx, line)
        y += ln.height + ln.end
    if y > BODY_END+.1:
        raise ValueError(f"Page {number} overflow by {y-BODY_END:.1f}pt")


def link(ctx, x, y, width, height, page):
    ctx.tag_begin(cairo.TAG_LINK, f"page={page} rect=[{x} {y} {width} {height}]")
    ctx.tag_end(cairo.TAG_LINK)


def contents(ctx, chapters, n, index_start):
    frame(ctx, n, "CONTENTS")
    work = n == 2
    title = "Studio workshops" if work else "Programming reference"
    write(ctx, LEFT, 57, title, 29, SERIF, bold=True)
    write(ctx, LEFT, 109, "Follow a task from the editor to the running Spectrum." if work else
          "Language guides, machine formats, listings and routine contracts.", 10.7, ink=SOFT)
    cs = [(c.title, c.first) for c in chapters if c.workshop == work]
    if not work: cs.append(("Subject and routine index", index_start))
    step = min(32, 614/len(cs))
    y = 148
    for name, page in cs:
        write(ctx, LEFT, y, name, 11.3, width=440)
        write(ctx, LEFT+450, y, str(page), 11.3, ink=TEAL, bold=True)
        rect(ctx, LEFT, y+step-4, WIDTH, .45, RULE)
        link(ctx, LEFT, y-1, WIDTH, step-1, page)
        y += step


def cover(ctx):
    rect(ctx, 0, 0, W, H, "#173039")
    ink = "#EAF3EF"
    write(ctx, LEFT, 65, "F E R R I T E", 17, ink="#9CD9C9", bold=True)
    write(ctx, LEFT-1, 153, "Studio manual", 54, SERIF, ink, bold=True)
    write(ctx, LEFT, 255, "Create games for the ZX Spectrum", 19, ink=ink)
    # Eight-by-eight cells with native ink/paper geometry.
    for i, shade in enumerate(("#255F68","#3D837F","#63A594","#A1C9AB","#ECD590")):
        for j in range(12-i):
            rect(ctx, LEFT+j*33+i*17, 438+i*30, 25, 23, shade)
    rect(ctx, LEFT, 654, WIDTH, .8, "#63938C")
    write(ctx, LEFT, 680, "Graphics  /  Music  /  Code  /  Debugging", 14, ink=ink)
    write(ctx, LEFT, 726, "English edition     •     December 2026", 11, ink="#BFD5CF")


def index(chapters):
    # Find both workshop topics and actual register-reference definitions.
    entries = [(c.title, c.first) for c in chapters if c.workshop]
    for c in chapters:
        for i, page in enumerate(c.pages):
            for line in page:
                if line.text and (line.kind == "header" or re.fullmatch(r"[a-z][a-z0-9]*_[a-z0-9_]+", line.text)):
                    term = line.text
                    if len(term) <= 46 and term not in ("Try it","What to compare","Call a cue"):
                        entries.append((term, c.first+i))
    seen = {}
    for name, page in entries:
        seen.setdefault(name, page)
    return sorted(seen.items(), key=lambda item: item[0].lower())


def draw_index(ctx, n, idx, publication="FERRITE  /  STUDIO MANUAL", title="Subject and routine index"):
    frame(ctx, n, "INDEX", publication)
    write(ctx, LEFT, 54, title, 26, SERIF, bold=True)
    width = 242
    rows = (len(idx)+1)//2
    for i,(name, page) in enumerate(idx):
        x = LEFT + (i//rows)*(width+12)
        y = 108 + (i%rows)*min(18, 670/max(rows,1))
        # Compress only the occasional long index entry, with all glyphs preserved.
        size = 9.3
        while layout(escape(name), SANS, size, width-30).get_line_count() > 1:
            size -= .25
        write(ctx, x, y, name, size, width=width-28)
        write(ctx, x+width-23, y, str(page), 9.3, ink=TEAL, bold=True)
        link(ctx, x, y, width, 13, page)


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog="Requires Python 3, Pycairo, PyGObject (Pango/PangoCairo), Pillow, Pandoc and the DejaVu / Old Standard fonts.")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    chapters = sources()
    index_pages = 6
    end = compose(chapters, 200-3-index_pages, 11.4)
    entries = index(chapters)
    print(f"{len(chapters)} chapters; {len(entries)} index entries; index starts on page {end}")
    if end != 201-index_pages:
        raise ValueError("Folio count changed")
    dest = args.output.resolve()
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(prefix=".ferrite-manual-", suffix=".pdf", dir=dest.parent, delete=False) as f:
        tmp = Path(f.name)
    try:
        surface = cairo.PDFSurface(str(tmp), W, H)
        for key, val in [
            (cairo.PDF_METADATA_TITLE, "Ferrite Studio Manual"),
            (cairo.PDF_METADATA_AUTHOR, "Paul Anderson"),
            (cairo.PDF_METADATA_SUBJECT, "Create games for the ZX Spectrum"),
            (cairo.PDF_METADATA_CREATE_DATE, "2026-12-09T00:00:00Z"),
            (cairo.PDF_METADATA_MOD_DATE, "2026-12-09T00:00:00Z"),
        ]:
            surface.set_metadata(key, val)
        ctx = cairo.Context(surface)
        cover(ctx)
        ctx.show_page()
        for n, work in ((2, True), (3, False)):
            title = "Studio workshops" if work else "Programming reference"
            group = surface.add_outline(0, title, f"page={n}", 0)
            for c in chapters:
                if c.workshop == work:
                    surface.add_outline(group, c.title, f"page={c.first}", 0)
            contents(ctx, chapters, n, end)
            ctx.show_page()
        for c in chapters:
            for i, page in enumerate(c.pages):
                draw_content(ctx, c, c.first+i, page)
                ctx.show_page()
        group = surface.add_outline(0, "Subject and routine index", f"page={end}", 0)
        for i in range(index_pages):
            part = entries[len(entries)*i//index_pages: len(entries)*(i+1)//index_pages]
            surface.add_outline(group, part[0][0] + " – " + part[-1][0], f"page={end+i}", 0)
            draw_index(ctx, end+i, part)
            ctx.show_page()
        surface.finish()
        tmp.chmod(0o644)
        os.replace(tmp, dest)
    finally:
        tmp.unlink(missing_ok=True)
    print(dest)

if __name__ == "__main__":
    main()
