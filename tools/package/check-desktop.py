#!/usr/bin/env python3
"""Extract a desktop archive, check its contents and rebuild the Linux game tapes."""
import argparse
import functools
import hashlib
import json
import operator
from pathlib import Path, PureWindowsPath
import re
import subprocess
import tarfile
import tempfile
import zipfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_tap(path):
    data = path.read_bytes()
    offset = 0
    while offset < len(data):
        size = int.from_bytes(data[offset:offset + 2], "little")
        block = data[offset + 2:offset + 2 + size]
        require(size >= 2 and len(block) == size and functools.reduce(operator.xor, block) == 0,
                f"Invalid TAP block at {offset} in {path}")
        offset += 2 + size
    require(offset > 0, f"Empty TAP: {path}")


def verify_windows(package, executables):
    for name in executables:
        binary = package / (name + ".exe")
        header = subprocess.check_output(["x86_64-w64-mingw32-objdump", "-p", binary], text=True)
        imports = sorted({item.lower() for item in re.findall(r"DLL Name: (\S+)", header)})
        require("PE32+" in header and "pei-x86-64" in header, f"Expected Win64: {binary}")
        require(imports and not any(re.search(r"libgcc|libwinpthread|libstdc\+\+", i) for i in imports),
                f"Unexpected DLL imports in {name}: {imports}")
        print(f"{binary.name} imports {', '.join(imports)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("evidence", type=Path, help="parent directory for a fresh extraction")
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[2]
    version = re.search(r'^version = "(.*)"$', (repo / "crates/ferrite/Cargo.toml").read_text(), re.M)[1]
    args.evidence.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="extracted-", dir=args.evidence.resolve()))
    print(f"Evidence: {out}", flush=True)
    windows = args.archive.suffix == ".zip"
    if windows:
        with zipfile.ZipFile(args.archive) as archive:
            require(archive.testzip() is None, "Windows ZIP integrity check failed")
            archive.extractall(out)
    else:
        with tarfile.open(args.archive) as archive:
            archive.extractall(out, filter="data")
    [package] = out.iterdir()
    require(package.name.startswith(f"ferrite-{version}-"), f"Unexpected version in {package.name}")
    for name in ("RELEASE-NOTES.md", "README.md", "AGENTS.md", "AI-REFERENCE.md",
                 "Programmers-Guide.html", "Ferrite-Studio-Manual.pdf", "THIRD-PARTY-LICENSES.txt",
                 "THIRD-PARTY-NOTICES.txt", "ROMS-COPYRIGHT.txt", "web-port/pkg/ferrite_web_bg.wasm"):
        require((package / name).stat().st_size > 32, f"Missing package resource {name}")
    for name, source in (("RELEASE-NOTES.md", "RELEASE-NOTES.md"), ("README.md", "tools/package/PACKAGE-README.md"),
                         ("AI-REFERENCE.md", "docs/studio/AI-REFERENCE.md"), ("AGENTS.md", "tools/package/AGENTS.md"),
                         ("ROMS-COPYRIGHT.txt", "roms/README.copyright")):
        require((package / name).read_bytes() == (repo / source).read_bytes(), f"Stale package resource {name}")
    for name in ("Ferrite-Studio-Manual.pdf", "Programmers-Guide.html"):
        companion = args.archive.parent / name
        if companion.is_file():
            require((package / name).read_bytes() == companion.read_bytes(), f"Installed and standalone {name} differ")
    collection = args.archive.parent / "Ferrite-Spectrum-Games.zip"
    if collection.is_file():
        with zipfile.ZipFile(collection) as archive:
            entries = archive.read("Ferrite-Spectrum-Games/TAP-SHA256.txt").decode().splitlines()
            require(len(entries) == 22, "Expected twenty anthology games, an alternative BASIC edition and Cinder Convoy")
            for entry in entries:
                digest, relative = entry.split("  ", 1)
                require(hashlib.sha256((package / relative).read_bytes()).hexdigest() == digest,
                        f"Desktop and standalone game tapes differ: {relative}")
                sidecar = Path(relative).with_suffix(".fdbg")
                require((package / sidecar).read_bytes() == archive.read(f"Ferrite-Spectrum-Games/{sidecar.as_posix()}"),
                        f"Desktop and standalone debug maps differ: {sidecar}")
        print("All 22 collection tapes and source maps match the standalone games ZIP.")
    games = package / "games"
    projects = sorted((games / "anthology").rglob("ferrite-game.toml"))
    require(len(projects) == 21 and len(list((games / "anthology").glob("*/ferrite-game.toml"))) == 20,
            "Expected twenty anthology projects and the alternative BASIC edition")
    projects.extend(games / name / "ferrite-game.toml" for name in ("cinder-convoy", "showcase"))
    for manifest in projects:
        require(manifest.is_file(), f"Missing {manifest}")
        build = manifest.parent / "build"
        [tape] = build.glob("*.tap")
        verify_tap(tape)
        debug = json.loads(tape.with_suffix(".fdbg").read_text())
        require(debug["files"] and all(not (Path(f["path"]).is_absolute() or PureWindowsPath(f["path"]).is_absolute())
                                       for f in debug["files"]), f"Non-portable source map for {tape}")
        original = {p: p.read_bytes() for p in build.iterdir() if p.suffix in (".tap", ".tzx", ".fdbg")}
        if not windows:
            for path in original:
                path.unlink()
            subprocess.run([package / "zxc", "build", manifest.parent], check=True, stdout=subprocess.DEVNULL)
            for path, data in original.items():
                require(path.read_bytes() == data, f"Rebuilt file differs: {path}")
        for path, data in original.items():
            print(f"{hashlib.sha256(data).hexdigest()}  {path.relative_to(package)}")
    showcase = games / "showcase/build"
    for name in ("glimmerwood.tap", "glimmerwood.tzx"):
        require((showcase / name).read_bytes() == (repo / "games/showcase" / name).read_bytes(), name)
    require((package / "web-port/games/glimmerwood.tzx").read_bytes() == (showcase / "glimmerwood.tzx").read_bytes(),
            "The web player uses a different Glimmerwood tape")
    executables = ("ferrite", "zxc", "zx-lang-server", "ferrite-mcp")
    suffix = ".exe" if windows else ""
    studio = (package / ("ferrite" + suffix)).read_bytes()
    mcp = (package / ("ferrite-mcp" + suffix)).read_bytes()
    require((repo / "README.md").read_bytes() in studio, "The embedded Studio help predates this checkout")
    for source in ("docs/studio/AI-REFERENCE.md", "crates/zx-music/README.md", "crates/zx-gfx/README.md",
                   "crates/zx-pack/README.md", "crates/zxc/README.md", "docs/studio/DAP.md"):
        guide = (repo / source).read_bytes()
        require(guide in studio and guide in mcp, f"Stale embedded Studio or MCP reference: {source}")
    if windows:
        verify_windows(package, executables)
        for value in ("FileVersion", "ProductVersion", version, "Ferrite Studio"):
            require(value.encode("utf-16le") in studio, f"Missing Windows version resource: {value}")
        require((package / "windows-smoke.ps1").read_bytes() == (repo / "tools/package/windows-smoke.ps1").read_bytes(),
                "Stale Windows acceptance script")
    else:
        for name in executables:
            binary = package / name
            value = subprocess.check_output([binary, "--version"], text=True).strip()
            print(value)
            if name == "ferrite":
                require(value == f"ferrite {version}", f"Studio version mismatch: {value}")
            syms = subprocess.check_output(["readelf", "--version-info", binary], text=True)
            glibc = max(tuple(map(int, s.split("."))) for s in re.findall(r"GLIBC_([0-9.]+)", syms))
            print(f"{name} newest GLIBC symbol: " + ".".join(map(str, glibc)))
        for demo in ("demo", "demo-c", "demo-bas"):
            subprocess.run([package / "zxc", "build", games / "kit" / demo], check=True, stdout=subprocess.DEVNULL)
    print(f"Passed package checks: {package}")


if __name__ == "__main__":
    main()
