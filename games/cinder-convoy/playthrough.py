#!/usr/bin/env python3
"""Play Cinder Convoy from its built tape and measure the cadence of the winning drive."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


GAME = Path(__file__).resolve().parent
FIELDS = (
    "mode rover_x rover_y hull pulses distance gates gate_hp relay_y relay_phase "
    "invulnerable jammed score_tens best_tens updates"
).split()


class Machine:
    def __init__(self, process):
        self.process = process
        self.sequence = 0
        symbols = json.loads((GAME / "build/cinder.fdbg").read_text())["symbols"]
        self.symbols = {entry[0].lstrip("_"): entry[1] for entry in symbols}
        self.base = min(self.symbols[field] for field in FIELDS)
        self.length = max(self.symbols[field] + self.size(field) for field in FIELDS) - self.base
        self.frame = 0
        self.request("initialize", {
            "protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "cinder-playthrough", "version": "1"},
        })

    @staticmethod
    def size(field):
        return 2 if field == "updates" else 1

    def request(self, method, params):
        self.sequence += 1
        msg = {"jsonrpc": "2.0", "id": self.sequence, "method": method, "params": params}
        self.process.stdin.write(json.dumps(msg) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError("MCP server exited before replying")
        reply = json.loads(line)
        if "error" in reply:
            raise RuntimeError(reply["error"])
        return reply["result"]

    def tool(self, tool, **arguments):
        reply = self.request("tools/call", {"name": tool, "arguments": arguments})
        if reply.get("isError"):
            raise RuntimeError(f"{tool}: {reply['content']}")
        return reply["content"]

    def state(self):
        dump = self.tool("read_memory", address=self.base, length=self.length)[0]["text"]
        # MCP hex dump columns: address, sixteen hexadecimal bytes, ASCII and symbols.
        data = bytes.fromhex(" ".join(line[6:53] for line in dump.splitlines()))
        state = {}
        for field in FIELDS:
            offset = self.symbols[field] - self.base
            state[field] = int.from_bytes(data[offset:offset + self.size(field)], "little")
        return state

    def expect(self, **values):
        state = self.state()
        for field, value in values.items():
            if state[field] != value:
                raise AssertionError(f"Frame {self.frame}, {field}: expected {value}, got {state[field]}")

    def run(self, frames, keys=(), joystick=()):
        reply = self.tool("run_frames", frames=frames, inputs=[
            {"at": 0, "frames": frames, "keys": keys, "joystick": joystick}
        ])[0]["text"]
        if not reply.startswith(f"ran {frames} of {frames} frames"):
            raise RuntimeError(reply)
        self.frame += frames


def drive(machine, model):
    machine.tool("load_file", path="build/cinder.tap", model=model)
    machine.run(186 if model == "48k" else 184)
    if "PRESS FIRE TO DEPLOY" not in machine.tool("screen_text")[0]["text"]:
        raise AssertionError("Title screen did not appear")
    machine.expect(mode=0)
    updates = []

    def measure(frames, keys=()):
        for _ in range(frames):
            machine.run(1, keys)
            state = machine.state()
            count = state["updates"]
            if state["mode"] in (1, 2) and count > len(updates):
                if count != len(updates) + 1:
                    raise AssertionError(f"Missed update {len(updates) + 1} at frame {machine.frame}")
                updates.append(machine.frame)

    measure(12 if model == "48k" else 11, ["m"])
    measure(16)
    machine.expect(mode=1, hull=4, pulses=2, rover_y=132)
    machine.tool("save_state", name="opening")

    # One continuous drive from deployment to delivery. Each item holds the
    # listed keys for the indicated number of guest video frames.
    for frames, keys, checkpoint in [
        (18, ["q"], {"distance": 1, "rover_y": 116}),
        (84, ["q"], {"distance": 30, "gate_hp": 3}),
        (39, ["space"], {"pulses": 1, "gate_hp": 2}),
        (35, ["o"], {}), (16, ["m"], {"gates": 1}),
        (8, [], {}), (80, ["q", "m"], {"distance": 70}),
        (80, ["q"], {}), (86, ["p"], {}), (28, ["m"], {"gates": 2}),
        (136, ["q"], {}), (56, ["o"], {}), (52, ["m"], {"gates": 3}),
        (48, ["q"], {}), (24, [], {"mode": 2, "hull": 1, "distance": 202, "score_tens": 38}),
    ]:
        measure(frames, keys)
        if checkpoint:
            machine.expect(**checkpoint)
    gaps = [right - left for left, right in zip(updates, updates[1:])]
    if len(gaps) != 390 or set(gaps) != {2}:
        raise AssertionError(f"{model}: expected 390 two-frame intervals, got {len(gaps)} with lengths {set(gaps)}")
    machine.run(12, joystick=["fire"])
    machine.run(16)
    machine.expect(mode=1, hull=4, gates=0, pulses=2, score_tens=0, best_tens=38)

    # Exercise alternate outcomes from a saved, unmodified machine state.
    machine.tool("restore_state", name="opening")
    machine.run(14, ["p"])
    machine.expect(rover_x=134, distance=0)
    machine.run(10, ["a"])
    machine.expect(rover_y=140, distance=0)
    machine.tool("restore_state", name="opening")
    machine.run(48, ["p"])
    machine.tool("save_state", name="relay")
    for phase, wait, effect in [(0, 92, {"pulses": 3}), (1, 144, {"invulnerable": 31}), (2, 40, {"jammed": 34})]:
        machine.tool("restore_state", name="relay")
        machine.run(wait)
        machine.run(24, ["m"])
        machine.expect(mode=1, relay_y=255, relay_phase=phase, **effect)
    machine.tool("restore_state", name="opening")
    machine.run(36, ["o"])
    machine.run(276)
    machine.expect(mode=3, hull=0)
    machine.run(12, ["m"])
    machine.run(20)
    machine.expect(mode=1, hull=4)
    return {
        "machine": model, "updates": len(updates), "first_update_frame": updates[0],
        "last_update_frame": updates[-1], "two_frame_intervals": len(gaps),
        "tape_sha256": hashlib.sha256((GAME / "build/cinder.tap").read_bytes()).hexdigest(),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mcp", default="ferrite-mcp", help="Path to the packaged or built ferrite-mcp executable")
    parser.add_argument("--model", choices=("48k", "128k"), help="Test just one machine (default: both)")
    args = parser.parse_args()
    for model in ([args.model] if args.model else ["48k", "128k"]):
        with tempfile.TemporaryDirectory(prefix="ferrite-cinder-") as private:
            env = os.environ.copy()
            for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"):
                env[key] = str(Path(private) / key)
            with subprocess.Popen([args.mcp, "--project", str(GAME), "--model", model],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env) as process:
                try:
                    result = drive(Machine(process), model)
                finally:
                    process.stdin.close()
                print(json.dumps(result), flush=True)


if __name__ == "__main__":
    main()
