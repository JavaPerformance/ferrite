#!/usr/bin/env python3
"""Build the standalone editable games ZIP with the desktop package's project staging."""
import argparse
import hashlib
from pathlib import Path
import shutil
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from anthology import stage


def bundle(output, compiler):
    root = Path(__file__).resolve().parents[2]
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".ferrite-games-", dir=output.parent) as private:
        package = Path(private) / "Ferrite-Spectrum-Games"
        games = package / "games"
        kit = games / "kit"
        kit.mkdir(parents=True)
        for path in sorted((root / "games/kit").glob("*.asm")):
            shutil.copyfile(path, kit / path.name)
        shutil.copyfile(root / "games/kit/README.md", kit / "README.md")
        shutil.copyfile(root / "LICENSE", package / "LICENSE")
        shutil.copyfile(root / "tools/package/GAMES-README.md", package / "README.md")
        shutil.copytree(root / "licenses/boriel", package / "licenses/boriel")
        stage(root / "games/anthology", games / "anthology", compiler, root / "games/cinder-convoy",
              root / "games/examples")
        tapes = sorted(games.rglob("*.tap"))
        if len(tapes) != 24:
            raise ValueError(f"Expected twenty games, one alternate edition, one bonus and two demos. Found {len(tapes)} tapes.")
        (package / "TAP-SHA256.txt").write_text(
            "".join(f"{hashlib.sha256(tape.read_bytes()).hexdigest()}  {tape.relative_to(package).as_posix()}\n"
                    for tape in tapes),
            encoding="utf-8",
        )
        archive = Path(private) / "collection.zip"
        with ZipFile(archive, "w") as out:
            for path in sorted(p for p in package.rglob("*") if p.is_file()):
                # The ZIP epoch and uniform permissions make archives independent
                # of the checkout's clock, ownership, umask and temporary path.
                item = ZipInfo(path.relative_to(package.parent).as_posix())
                item.create_system = 3
                item.external_attr = 0o100644 << 16
                out.writestr(item, path.read_bytes(), compress_type=ZIP_DEFLATED, compresslevel=9)
        archive.replace(output)
    print(output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("output", type=Path, help="Destination ZIP")
    cli.add_argument("compiler", type=Path, help="Host-native zxc executable")
    args = cli.parse_args()
    bundle(args.output.resolve(), args.compiler.resolve(strict=True))
