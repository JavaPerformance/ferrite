#!/usr/bin/env python3
"""Replay six C anthology titles using only keyboard input on the packaged emulator."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib


FIXTURES = Path(__file__).resolve().with_name("anthology")


def replay(project, fixture, executable):
    manifest = tomllib.loads((project / "ferrite-game.toml").read_text())
    tape = Path("build") / (manifest["name"] + ".tap")
    mapping = json.loads((project / tape.with_suffix(".fdbg")).read_text())
    symbols = {row[0].removeprefix("_"): row[1] for row in mapping["symbols"]}
    model = manifest["model"]
    command = [executable, "--project", str(project), "--model", model]
    with tempfile.TemporaryDirectory(prefix="ferrite-anthology-") as private:
        env = os.environ.copy()
        for key in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            env[key] = str(Path(private) / key)
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env) as server:
            sequence = 0

            def request(method, params):
                nonlocal sequence
                sequence += 1
                message = {"jsonrpc": "2.0", "id": sequence, "method": method, "params": params}
                server.stdin.write(json.dumps(message) + "\n")
                server.stdin.flush()
                line = server.stdout.readline()
                if not line:
                    raise RuntimeError(f"{project.name}: MCP server closed during {method}")
                reply = json.loads(line)
                if "error" in reply:
                    raise RuntimeError(reply["error"])
                return reply["result"]

            def call(tool, **arguments):
                result = request("tools/call", {"name": tool, "arguments": arguments})
                if result.get("isError"):
                    raise RuntimeError(f"{tool}: {result['content']}")
                return result["content"][0]["text"]

            frame = 0
            checks = 0
            try:
                request("initialize", {
                    "protocolVersion": "2024-11-05", "capabilities": {},
                    "clientInfo": {"name": "anthology-playthrough", "version": "1"},
                })
                call("load_file", path=tape.as_posix(), model=model)
                for line in fixture.read_text().splitlines():
                    words = line.partition("#")[0].split()
                    if not words:
                        continue
                    if words[0] == "expect":
                        for assertion in words[1:]:
                            name, expected = assertion.split("=")
                            dump = call("read_memory", address=symbols[name], length=1)
                            actual = int(dump[6:8], 16)
                            if actual != int(expected):
                                raise AssertionError(f"{project.name}, frame {frame}: {assertion}, got {actual}")
                        checks += 1
                        continue
                    frames = int(words[0])
                    inputs = []
                    if len(words) > 1:
                        _, key, held, repeat = words
                        inputs = [{"at": frames * i, "frames": int(held), "keys": [key]} for i in range(int(repeat))]
                        frames *= int(repeat)
                    result = call("run_frames", frames=frames, inputs=inputs)
                    if not result.startswith(f"ran {frames} of {frames} frames"):
                        raise RuntimeError(result)
                    frame += frames
            finally:
                server.stdin.close()
    digest = hashlib.sha256((project / tape).read_bytes()).hexdigest()
    return {"project": project.name, "model": model, "frames": frame, "checkpoints": checks, "tape_sha256": digest}


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("games", type=Path, help="The games directory in a desktop package, games ZIP, or built checkout")
    cli.add_argument("--mcp", default="ferrite-mcp", help="The ferrite-mcp executable to run")
    args = cli.parse_args()
    for input_file in sorted(FIXTURES.glob("*.input")):
        result = replay(args.games.resolve() / "anthology" / input_file.stem, input_file, args.mcp)
        print(json.dumps(result), flush=True)
