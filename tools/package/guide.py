#!/usr/bin/env python3
"""Assemble the offline programmer's guide from the same sources as the Kit."""
import argparse
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[2]
SUBJECTS = {
    "C": ("c", "beacon-watch.png", "The first program lights cell (5, 10) and sets the border blue."),
    "BASIC": ("basic", "tide-gauge.png", "A reading of six puts the water line 48 pixels above the base."),
    "Game Kit": ("kit", "harbour-light.png", "The beacon stays green after the ship leaves the dock on a 128K."),
}


def programming_chapters(title):
    slug = SUBJECTS[title][0]
    for role, heading in (("user", "user guide"), ("reference", "reference")):
        yield chapter(f"{title} {heading}", f"docs/programming/{slug}-{role}.md", "")


CHAPTERS = [
    ("Build your first game", "docs/PROGRAMMERS-GUIDE.md", ""),
    ("Assembler", "crates/z80-asm/README.md", "## API"),
    ("C and BASIC compiler", "docs/manual/compiler.md", ""),
    ("C language", "crates/zxc-c/README.md", "## IR conventions"),
    ("BASIC language", "crates/zxc-basic/README.md", "| Stage | Module |"),
    ("Projects and tape builds", "crates/zx-pack/README.md", "## Tests"),
    ("Programming the Game Kit", "games/kit/README.md", "## Tests"),
    ("Graphics and sprite formats", "crates/zx-gfx/README.md", "## Tests"),
    ("Music and sound", "crates/zx-music/README.md", "## Tests"),
    ("Beeper audio on the 48K", "docs/manual/beeper.md", ""),
    ("Rooms and platforms", "games/rooms/README.md", "## Figures (tests/rooms.rs)"),
    ("Glimmerwood", "games/showcase/README.md", "## Tests"),
    ("Tideway road", "games/tideway/README.md", "## Sound"),
    ("Source debugging", "docs/studio/DAP.md", "## Tests"),
    ("Memory budget", "docs/studio/MEMORY.md", "## Tests and screenshots"),
    ("Testing game routines", "crates/zx-unit/README.md", "## API"),
]


def chapter(title, path, stop):
    text = (ROOT / path).read_text().split("\n", 1)[1].strip()
    if path == "crates/zxc-c/README.md":
        text = "## Language subset\n" + text.split("\n## Language subset\n", 1)[1]
    if stop:
        text = text.split("\n" + stop + "\n", 1)[0]
    text = text.replace("cd /root/thingy/ferrite", "cd path/to/ferrite")
    return f"# {title}\n\n{text}\n"


def contracts():
    sections = ["# Game Kit register reference",
                "Use the routine name to find its assembler implementation. The input and output registers "
                "appear in the signature. A cost is in Z80 T-states. A stack allowance is in bytes. "
                "Conditional routines require the corresponding module or configuration setting. "
                "The compiler generates C and BASIC declarations for the modules selected in each project."]
    for source in sorted((ROOT / "games/kit").glob("*.asm")):
        text = source.read_text()
        entries = []
        intro = []
        for line in text.splitlines():
            if not line.startswith(";") or line.startswith(";@"):
                break
            body = line[1:].strip()
            if body and not all(c in "=- " for c in body):
                intro.append(body)
            if len(intro) >= 8:
                break
        for match in re.finditer(r"^;@ (\w+\([^\n]+|\w+\(\))\n((?:;@ [ \t]+[^\n]*\n)*)", text, re.M):
            signature, details = match.groups()
            fields = [line[2:].strip() for line in details.splitlines()]
            if "internal" in fields:
                continue
            descriptions = [s[4:] for s in fields if s.startswith("doc ")]
            if not descriptions:
                # A routine's register contract often follows its description.
                # Only carry the comment if it actually names this routine.
                before = text[:match.start()].rstrip().splitlines()
                block = []
                for line in reversed(before[-18:]):
                    if not line.startswith(";") or line.startswith(";@") or line.startswith("; ---"):
                        break
                    block.append(line[1:].strip())
                name = signature.split("(")[0]
                for i, line in enumerate(reversed(block)):
                    if line.startswith(name + ":"):
                        descriptions = list(reversed(block))[i:]
                        break
            facts = [s for s in fields if s.startswith(("cost ", "stack ", "clobbers ", "requires "))]
            row = f"**{signature.split('(')[0]}**\n\n`{signature}`"
            if descriptions:
                row += "\n\n" + " ".join(descriptions)
            if facts:
                row += "\n\n" + " · ".join(facts)
            entries.append(row)
        if entries:
            sections.append(f"## {source.stem}\n\n" + " ".join(intro) + "\n\n" + "\n\n".join(entries))
    return "\n\n".join(sections)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    args = cli.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    # The original chapter list is also used by the fixed-folio Studio manual.
    # Use the current player-facing language references in the HTML edition.
    parts = [chapter(*args) for args in CHAPTERS[:3]]
    for subject in SUBJECTS:
        parts.extend(programming_chapters(subject))
    parts.extend(chapter(*args) for args in CHAPTERS[5:])
    for lang, filename in [("Assembler", "demo/main.asm"), ("C", "demo-c/main.c"), ("BASIC", "demo-bas/main.bas")]:
        program = (ROOT / "games/kit" / filename).read_text().rstrip()
        parts.append(f"# Playable example in {lang}\n\nSource file `games/kit/{filename}`.\n\n```\n{program}\n```")
    parts.append(contracts())
    content = "\n\n".join(parts)
    # A printed or single-file manual must stand on its own away from the checkout.
    # Keep code fences verbatim and retain titles of source-file references in prose.
    blocks = re.split(r"(^```[^\n]*\n.*?^```[ \t]*$)", content, flags=re.M | re.S)
    chapter_links = {
        f"programming/{slug}-{role}.md": f"#{subject.lower().replace(' ', '-')}-{suffix}"
        for subject, (slug, _, _) in SUBJECTS.items()
        for role, suffix in (("user", "user-guide"), ("reference", "reference"))
    }
    for i in range(0, len(blocks), 2):
        for path, anchor in chapter_links.items():
            blocks[i] = blocks[i].replace(f"]({path})", f"]({anchor})")
        blocks[i] = re.sub(r"\[([^\]\n]+)\]\((?!https?://|#)[^()\n]+\)", r"\1", blocks[i])
    command = ["pandoc", "--from=gfm", "--standalone", "--toc", "--toc-depth=2",
               "--metadata", "title=Ferrite Programmer’s Guide", "--metadata", "lang=en",
               "--metadata", "author=Paul Anderson", "--wrap=none",
               "--output", str(args.out / "Programmers-Guide.html")]
    subprocess.run(command, input="".join(blocks), text=True, check=True)


if __name__ == "__main__":
    main()
