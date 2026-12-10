#!/usr/bin/env python3
"""Exercise an extracted Ferrite package using the Studio's real UI and emulator."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import wave

from PIL import Image, ImageChops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path, help="extracted Linux package containing ferrite and games")
    parser.add_argument("output", type=Path, help="parent directory for a fresh run")
    args = parser.parse_args()
    package = args.package.resolve()
    binary = package / "ferrite"
    games = package / "games"
    fixtures = Path(__file__).resolve().with_name("studio")
    if not binary.is_file() or not (games / "cinder-convoy/ferrite-game.toml").is_file():
        parser.error("expected an extracted Ferrite package with the editable games")
    args.output.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="studio-", dir=args.output.resolve()))
    print(f"Studio qualification output: {out}", flush=True)
    shutil.copytree(fixtures, out, dirs_exist_ok=True)
    env = os.environ.copy()
    for key in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "HOME"):
        folder = out / "environment" / key.lower()
        folder.mkdir(parents=True, mode=0o700)
        env[key] = str(folder)
    env["PATH"] = str(package) + os.pathsep + env.get("PATH", "")
    # The project templates include shared modules by relative path.
    shutil.copytree(games, out / "games", ignore=shutil.ignore_patterns("build"))

    def run(section, name, size, model, project, *options, script=True):
        dest = out / section
        cmd = [binary, "--headless", "--no-audio", "--test-ui", "--model", model,
               "--size", size, "--config", dest / f"{name}.toml", *options]
        if script:
            cmd.extend(["--script", dest / f"{name}.script", "--script-out", dest])
        with (dest / f"{name}.log").open("w") as log:
            subprocess.run([*cmd, project], cwd=dest, env=env, stdout=log, stderr=subprocess.STDOUT,
                           check=True, timeout=180)

    music = out / "music/project"
    for action in ["compose", "help"]:
        run("music", action, "1600x1000", "128k", music, "--ui-mode", "studio")
    original = (music / "night-crossing.pt3").read_bytes()
    if not original or original != (music / "reopened.pt3").read_bytes():
        raise ValueError("reopened PT3 differs from the saved composition")
    with wave.open(str(music / "night-crossing.wav"), "rb") as audio:
        if not audio.getnframes():
            raise ValueError("exported WAV contains no audio frames")
    if not (music / "night-crossing.tap").stat().st_size:
        raise ValueError("exported music tape is empty")

    graphics = out / "graphics/project"
    source = graphics / "gen/wing.asm"
    generated_before = source.read_bytes().rstrip()
    for name in ("baseline", "edit", "reopen", "edited"):
        if name in ("baseline", "edited"):
            run("graphics", name, "1600x1000", "48k", graphics, "--open-window", "project-run",
                "--frames", "240", "--screenshot", out / "graphics" / f"{name}.png", script=False)
        else:
            run("graphics", name, "1600x1000", "48k", graphics, "--open-window", f"anim:{graphics}/gfx/art.zxa")
    if generated_before == source.read_bytes().rstrip():
        raise ValueError("editing the sprite produced identical assembler")
    with Image.open(out / "graphics/baseline.png") as before, Image.open(out / "graphics/edited.png") as after:
        a, b = before.convert("RGB"), after.convert("RGB")
        if (a.size != (352, 296) or b.size != a.size or
                ImageChops.difference(a, b).getbbox() != (169, 137, 170, 138) or
                a.getpixel((169, 137)) != (0, 0, 0) or b.getpixel((169, 137)) != (255, 255, 0)):
            raise ValueError("the running game's pixel change differed from the sprite edit")

    assets = out / "assets/project"
    shutil.copytree(fixtures / "graphics/project", assets, ignore=shutil.ignore_patterns("gen", "build"))
    lookup = bytes([0xAD, 0x60, 0x31, 0xFE, 0xD9, 0x28])
    (assets / "gfx/lookup.bin").write_bytes(lookup)
    run("assets", "link", "1600x1000", "48k", assets, "--ui-mode", "studio",
        "--open-window", f"anim:{assets}/gfx/art.zxa")
    tape = (assets / "build/silkwing.tap").read_bytes()
    song = (assets / "music/demo.pt3").read_bytes()
    if tape.count(song) != 1 or tape.count(lookup) != 1 or (assets / "gen/wing.asm").exists():
        raise ValueError("a clean Studio build did not embed each registered source once")
    for ext in ("h", "bas"):
        bindings = (assets / f"build/include/assets.{ext}").read_text()
        if any(name not in bindings for name in ("art_silkwing_0", "demo", "lookup")):
            raise ValueError(f"missing game labels in assets.{ext}")

    run("assets", "revise", "1600x1000", "48k", assets, "--ui-mode", "studio")
    edited_song = (assets / "music/demo.pt3").read_bytes()
    edited_tape = (assets / "build/silkwing.tap").read_bytes()
    if b"Silkwing tune" not in edited_song or edited_song == song or edited_tape.count(edited_song) != 1 or song in edited_tape:
        raise ValueError("the rebuilt game did not pick up the tracker edit")

    for action in ["close", "panel"]:
        run("project", action, "1250x820", "48k", out / "games/anthology/candle-census", "--ui-mode", "studio")
    run("cinder", "play", "1150x760", "48k", out / "games/cinder-convoy", "--ui-mode", "studio")
    print("Passed project asset registration and clean build, song round trip, sprite export, running pixel, Help, Close Project and Cinder Build & Run.")


if __name__ == "__main__":
    main()
