#!/usr/bin/env python3
"""Extract a desktop archive, check its contents and rebuild the Linux game tapes."""
import argparse
import functools
import hashlib
import json
import operator
import os
from pathlib import Path, PureWindowsPath
import re
import struct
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


def verify_stripped(path, windows):
    if windows:
        with path.open("rb") as stream:
            stream.seek(0x3C)
            pe_offset, = struct.unpack("<I", stream.read(4))
            stream.seek(pe_offset)
            require(stream.read(4) == b"PE\0\0", f"Missing PE signature: {path.name}")
            # The PE/COFF file header puts the symbol table count at offset 12.
            stream.seek(pe_offset + 4 + 12)
            symbols, = struct.unpack("<I", stream.read(4))
            require(symbols == 0, f"COFF symbols still present: {path.name}")
        sections = subprocess.check_output(["x86_64-w64-mingw32-objdump", "-h", path], text=True)
    else:
        sections = subprocess.check_output(["readelf", "-SW", path], text=True)
    require(not re.search(r"\s\.(?:symtab\s|z?debug(?:_|\s))", sections), f"Debug sections still present: {path.name}")


def verify_windows(package, executables):
    for name in executables:
        binary = package / (name + ".exe")
        header = subprocess.check_output(["x86_64-w64-mingw32-objdump", "-p", binary], text=True)
        imports = sorted({item.lower() for item in re.findall(r"DLL Name: (\S+)", header)})
        require("PE32+" in header and "pei-x86-64" in header, f"Expected Win64: {binary}")
        runtime = r"libgcc|libwinpthread|libstdc\+\+|^vcruntime|^msvcp\d|^concrt\d|^libllvm"
        require(imports and not any(re.search(runtime, i) for i in imports),
                f"Unbundled runtime DLL in {name}: {imports}")
        print(f"{binary.name} imports {', '.join(imports)}")


def render_cinder_title(package, output):
    from PIL import Image, ImageChops, ImageStat

    output.mkdir(parents=True)
    private = output / "profile"
    private.mkdir(mode=0o700)
    env = os.environ.copy()
    for var in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR"):
        env[var] = str(private)
    png = output / "cinder.png"
    with (output / "render.log").open("w") as log:
        subprocess.run([package / "ferrite", "--headless", "--no-audio", "--model", "48k",
                        "--frames", "300", "--filter", "sharp", "--size", "704x592", "--screenshot", png,
                        package / "games/cinder-convoy/build/cinder.tap"],
                       check=True, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=180)
    with Image.open(png) as raw, Image.open(output / "cinder-gpu.png") as rendered:
        screen, gpu = raw.convert("RGB"), rendered.convert("RGB")
        require(screen.size == (352, 296) and gpu.size == (704, 592), "Unexpected guest or GPU dimensions")
        # The verified 48K title at frame 300 (RGB pixels, independent of PNG encoding).
        expected = "5bcf190e173533ec343324e1a59947b764397e4a9ce08b4acd1085ae5563bf1e"
        require(hashlib.sha256(screen.tobytes()).hexdigest() == expected, "Cinder Convoy title differs")
        # The display corrects pixel aspect ratio. Compare the scene at a common
        # resolution, allowing small sampling differences across Vulkan drivers.
        require(gpu.getbbox() is not None, "Black GPU readback")
        previews = [im.crop(im.getbbox()).resize((32, 24), Image.Resampling.BOX) for im in (screen, gpu)]
        delta = ImageStat.Stat(ImageChops.difference(*previews)).mean
        require(max(delta) < 8, f"GPU did not render the expected game screen: {delta}")
    print(f"Packaged Studio rendered Cinder Convoy on Vulkan: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("evidence", type=Path, help="parent directory for a fresh extraction")
    parser.add_argument("--native-tools", type=Path, help="compare packaged binaries with the native PGO build")
    parser.add_argument("--render", type=Path, help="render Cinder Convoy with the extracted Linux Studio in a new directory")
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
    for shot in ("cinder-convoy-studio.png", "game-library.png", "graphics-rooms.png", "music-scopes.png"):
        require((package / "screenshots" / shot).read_bytes() == (repo / "docs/screenshots" / shot).read_bytes(),
                f"Packaged README screenshot differs: {shot}")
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
    if args.native_tools:
        info = json.loads((args.native_tools / "build-info.json").read_text())
        target = "x86_64-pc-windows-msvc" if windows else "x86_64-unknown-linux-gnu"
        require(info["version"] == version and info["target"] == target, "Native build provenance differs")
        require(info["opt_level"] == 2 and info["lto"] == "fat" and info["codegen_units"] == 1
                and info["target_cpu"] == "x86-64-v2" and info["panic"] == "unwind" and info["strip"] == "symbols",
                "Unexpected release compiler settings")
        require(not windows or info["static_msvc_crt"], "The Windows package requires a static CRT")
        for lock in ("Cargo.lock", "crates/ferrite/Cargo.lock"):
            require(hashlib.sha256((repo / lock).read_bytes()).hexdigest() == info["lock_sha256"][lock],
                    f"Native build uses a different {lock}")
        for name in executables:
            filename = name + suffix
            executable = (package / filename).read_bytes()
            require(executable == (args.native_tools / filename).read_bytes()
                    and hashlib.sha256(executable).hexdigest() == info["binary_sha256"][filename]
                    and info["raw_profiles"][name] > 0,
                    f"Packaged {filename} differs from the native build")
            verify_stripped(package / filename, windows)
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
        if args.render:
            render_cinder_title(package, args.render.resolve())
    print(f"Passed package checks: {package}")


if __name__ == "__main__":
    main()
