#!/usr/bin/env python3
"""Stage the anthology's editable sources and build each shipped tape in place."""
import argparse
import json
from pathlib import Path, PureWindowsPath
import shutil
import subprocess


def stage(source: Path, destination: Path, compiler: Path, bonus: Path | None = None,
          examples: Path | None = None) -> None:
    projects = sorted(source.glob('*/ferrite-game.toml'))
    if len(projects) != 20 or not (source / 'README.md').is_file():
        raise SystemExit('The anthology requires its index and all twenty projects.')
    ignore = shutil.ignore_patterns('build', 'release', 'tmp', '.ferrite', '__pycache__', '*.pyc')
    shutil.copytree(source, destination, ignore=ignore)
    manifests = sorted(destination.rglob('ferrite-game.toml'))
    if bonus:
        bonus_dest = destination.parent / bonus.name
        shutil.copytree(bonus, bonus_dest, ignore=ignore)
        manifests.append(bonus_dest / 'ferrite-game.toml')
    if examples:
        examples_dest = destination.parent / 'examples'
        shutil.copytree(examples, examples_dest, ignore=ignore)
        manifests.extend(sorted(examples_dest.glob('*/ferrite-game.toml')))
    # Includes the independent BASIC edition of The Bell Below. Building from
    # the staged tree exercises includes and Kit paths exactly as shipped.
    for manifest in manifests:
        project = manifest.parent
        subprocess.run([compiler, 'build', project], check=True)
        output = project / 'build'
        tapes = list(output.glob('*.tap'))
        if len(tapes) != 1 or tapes[0].stat().st_size < 20:
            raise SystemExit(f'Expected one playable tape in {output}')
        # Keep the compiler's matching source map beside each playable tape
        # so debugging works in the extracted package before its first rebuild.
        sidecar = tapes[0].with_suffix('.fdbg')
        mapping = json.loads(sidecar.read_text(encoding='utf-8'))
        for item in mapping['files']:
            name = item['path']
            if Path(name).is_absolute() or PureWindowsPath(name).is_absolute():
                raise SystemExit(f'Non-portable debug source {name!r} in {sidecar}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('compiler', type=Path)
    parser.add_argument('--bonus', type=Path,
                        help='Stage an additional project alongside the anthology so its relative includes resolve.')
    parser.add_argument('--examples', type=Path, help='Stage and build the short playable examples.')
    args = parser.parse_args()
    stage(args.source, args.destination, args.compiler.resolve(strict=True), args.bonus, args.examples)
