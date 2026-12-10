#!/usr/bin/env python3
"""Collect the notice files shipped by dependencies of the packaged executables."""
import argparse
import json
import re
import subprocess
from pathlib import Path


def collect(root, inventory, target, cargo):
    packaged = set()
    for line in inventory.read_text().splitlines():
        match = re.match(r"(\S+) v(\S+)", line)
        if match:
            packaged.add(match.groups())
    crates = {}
    for manifest in (root / "Cargo.toml", root / "crates/ferrite/Cargo.toml"):
        metadata = subprocess.check_output([
            *cargo, "metadata", "--locked", "--format-version", "1",
            *(["--features", "llvm-static"] if manifest.parent != root else []),
            "--filter-platform", target, "--manifest-path", manifest,
        ])
        for package in json.loads(metadata)["packages"]:
            key = (package["name"], package["version"])
            if package["source"] and key in packaged:
                crates[key] = package
    if not crates:
        raise RuntimeError("The licence inventory does not match Cargo metadata")

    for key, package in sorted(crates.items()):
        folder = Path(package["manifest_path"]).parent
        files = set()
        if package["license_file"]:
            files.add(folder / package["license_file"])
        for path in folder.rglob("*"):
            name = path.name.lower()
            if path.is_file() and (
                re.search(r"(?:^|[-_.])(licen[cs]e|copying|copyright|notice|unlicense)(?:$|[-_.])", name)
                or (path.parent.name == "fonts" and path.suffix == ".txt")
            ):
                files.add(path)
        print(f"\n{' '.join(key)}\nDeclared licence: {package['license'] or 'see licence file'}")
        if not files:
            print("This crate archive supplies its licence identifier in Cargo.toml.")
        for path in sorted(files):
            print(f"\n--- {path.relative_to(folder)} ---")
            print(path.read_text(encoding="utf-8", errors="replace").rstrip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inventory", type=Path)
    parser.add_argument("target")
    parser.add_argument("cargo", nargs="+")
    args = parser.parse_args()
    collect(Path(__file__).resolve().parents[2], args.inventory, args.target, args.cargo)
