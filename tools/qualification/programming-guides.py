#!/usr/bin/env python3
"""Check the listings readers copy from the C, BASIC and Game Kit guides."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def listings(chapter, language):
    source = (ROOT / "docs/programming" / f"{chapter}.md").read_text()
    return re.findall(rf"^```{language}\n(.*?)\n```$", source, re.M | re.S)


def check(zxc, work):
    def run(*args):
        result = subprocess.run([zxc, *args], cwd=work, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if result.returncode:
            raise RuntimeError(f"zxc {' '.join(args)}\n{result.stdout}")
        return result.stdout

    def expect(output, marker):
        if marker not in output:
            raise ValueError(f"Expected {marker!r} in:\n{output}")

    def write(filename, body):
        (work / filename).write_text(body + "\n")

    first, movement, keyboard = listings("c-user", "c")
    for program, result in ((first, 5), (movement, 31)):
        write("main.c", program)
        for options in ([], ["--release"]):
            expect(run("run", "main.c", *options), f"result {result} ")
    write("main.c", movement.partition("int main(void)")[0] + keyboard)
    write("ferrite-game.toml", listings("c-user", "toml")[0])
    run("build", ".")

    score, call = listings("c-reference", "c")
    write("score.c", score)
    expect(run("run", "score.c"), "result 5 ")
    write("main.c", call)
    write("twice.asm", listings("c-reference", "asm")[0])
    manifest = listings("c-user", "toml")[0]
    write("ferrite-game.toml", 'sources = ["twice.asm"]\n' + manifest)
    run("build", ".")
    expect(run("run", "main.c", "twice.asm", "-I", "build/include"), "result 42 ")

    reading, harbour_log, gauge = listings("basic-user", "basic")
    for level, message in ((6, "Gate open"), (4, "Gate closed"), (5, "Gate open")):
        write("main.bas", reading.replace("= 6", f"= {level}", 1))
        expect(run("run", "main.bas"), message)
    for program, message in ((harbour_log, "Passes 3"),
                             (harbour_log.replace("BYREF ", ""), "Passes 0")):
        write("main.bas", program)
        expect(run("run", "main.bas"), message)
    write("ferrite-game.toml", listings("basic-user", "toml")[0])
    for program in (harbour_log, gauge):
        write("main.bas", program)
        run("build", ".")
    record, data = listings("basic-reference", "basic")
    for program, message in ((record, "7 9"), (data, "3 7")):
        write("main.bas", program)
        expect(run("run", "main.bas"), message)

    kit = work / "kit"
    kit.mkdir()
    for source in (ROOT / "games/kit").glob("*.asm"):
        shutil.copy2(source, kit)
    harbour = kit / "harbour"
    shutil.copytree(ROOT / "games/kit/demo-c", harbour, ignore=shutil.ignore_patterns("build"))
    manifest = harbour / "ferrite-game.toml"
    manifest.write_text(manifest.read_text().replace('"kitdemoc"', '"harbour"')
                        .replace('"Ferrite Game Kit demo (C)"', '"Harbour Light"'))
    (harbour / "main.c").write_text(listings("kit-user", "c")[0] + "\n")
    run("build", "kit/harbour")
    if not (harbour / "build/harbour.tap").is_file():
        raise ValueError("Harbour Light tape missing")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zxc", type=Path, help="path to the native zxc executable")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as scratch:
        check(args.zxc.resolve(), Path(scratch))
    print("C, BASIC and Game Kit guide listings passed")
