#!/usr/bin/env python3
"""Check an extracted macOS bundle and record its post-signing executable digests."""
import ctypes
import hashlib
import json
import plistlib
import tempfile
from pathlib import Path
import platform
import re
import subprocess
import sys
import zipfile

import llvm_sdk


def digest(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_game_tapes(resources, collection):
    prefix = "Ferrite-Spectrum-Games/"
    entries = collection.read(prefix + "TAP-SHA256.txt").decode("utf-8").splitlines()
    listed = set()
    for entry in entries:
        expected, relative = entry.split("  ", 1)
        name = prefix + relative
        data = collection.read(name)
        if name in listed or hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"Invalid standalone tape checksum entry: {relative}")
        if (resources / relative).read_bytes() != data:
            raise ValueError(f"Mac and standalone game builds differ: {relative}")
        listed.add(name)
    tapes = [name for name in collection.namelist() if name.endswith(".tap")]
    if not listed or len(tapes) != len(listed) or set(tapes) != listed:
        raise ValueError("Standalone tape files differ from their checksum manifest")


def main(app, native, shared, output):
    root = Path(__file__).resolve().parents[2]
    arch = platform.machine()
    cpu, target = {"arm64": ("apple-m1", "aarch64-apple-darwin"),
                   "x86_64": ("x86-64-v2", "x86_64-apple-darwin")}[arch]
    info = json.loads((native / "build-info.json").read_text())
    expected = dict(target=target, target_cpu=cpu, opt_level=3, lto="fat", codegen_units=1, strip="symbols")
    if any(info[key] != value for key, value in expected.items()):
        raise ValueError("Unexpected native macOS compiler settings")
    for path, expected_hash in info["lock_sha256"].items():
        if digest(root / path) != expected_hash:
            raise ValueError(f"Lockfile changed since the native build: {path}")
    shipped = {}
    for name in ("ferrite", "zxc", "zx-lang-server", "ferrite-mcp"):
        binary = app / "Contents/MacOS" / name
        if digest(native / name) != info["binary_sha256"][name] or info["raw_profiles"][name] < 1:
            raise ValueError(f"Missing native build or training evidence for {name}")
        if subprocess.check_output(["lipo", "-archs", binary], text=True).strip() != arch:
            raise ValueError(f"Wrong Mach-O architecture for {name}")
        symbols = subprocess.check_output(["nm", "-a", binary], text=True)
        if re.search(r"\st\s+__+(?:ZN|R)", symbols):
            raise ValueError(f"Unstripped Rust text symbols in {name}")
        subprocess.run([binary, "--version"], check=True)
        shipped[name] = digest(binary)
    driver = app / "Contents/Frameworks/libMoltenVK.dylib"
    ctypes.CDLL(str(driver)).vkGetInstanceProcAddr
    resources = app / "Contents/Resources"
    with (app / "Contents/Info.plist").open("rb") as stream:
        icon_name = plistlib.load(stream)["CFBundleIconFile"]
    with tempfile.TemporaryDirectory() as temp:
        iconset = Path(temp) / "Ferrite.iconset"
        subprocess.run(["iconutil", "-c", "iconset", resources / Path(icon_name).with_suffix(".icns"),
                        "-o", iconset], check=True)
        for name in ("icon_16x16.png", "icon_256x256.png", "icon_512x512@2x.png"):
            if not (iconset / name).is_file():
                raise ValueError(f"Missing macOS icon representation: {name}")
    if (resources / "LICENSE").read_bytes() != (root / "LICENSE").read_bytes():
        raise ValueError("Ferrite licence differs in the app bundle")
    for file in ("licenses/boriel/README.md", "licenses/boriel/AGPL-3.0.txt"):
        if (resources / file).read_bytes() != (root / file).read_bytes():
            raise ValueError(f"Stale Boriel notice in the app bundle: {file}")
    llvm_sdk.verify_notice(info, resources)
    studio = app / "Contents/MacOS/ferrite"
    llvm_sdk.check_studio(studio)
    subprocess.run([studio, "--test-llvm"], check=True, timeout=120)
    with zipfile.ZipFile(shared / "documents/Ferrite-Spectrum-Games.zip") as collection:
        verify_game_tapes(resources, collection)
    info.update(packaged_binary_sha256=shipped, moltenvk_version="1.4.1", moltenvk_sha256=digest(driver),
                signing="ad hoc")
    output.write_text(json.dumps(info, indent=2) + "\n")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
