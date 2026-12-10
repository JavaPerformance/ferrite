#!/usr/bin/env python3
"""Train and build Ferrite's four release executables on native Windows, Linux or macOS."""
import argparse
from contextlib import nullcontext
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from threading import Timer
import tomllib

import llvm_sdk

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "crates/ferrite/Cargo.toml"
TOOLS = {"zxc": "zxc", "zx-lang-lsp": "zx-lang-server", "ferrite-ai": "ferrite-mcp"}
NAMES = ("ferrite", *TOOLS.values())
OPT_LEVEL = 3
TARGET_CPU = {
    "x86_64-pc-windows-msvc": "x86-64-v2",
    "x86_64-unknown-linux-gnu": "x86-64-v2",
    "x86_64-apple-darwin": "x86-64-v2",
    "aarch64-apple-darwin": "apple-m1",
}


def command_text(*args):
    return subprocess.check_output(args, text=True, cwd=ROOT).strip()


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def toolchain():
    rust = command_text("rustc", "-vV")
    fields = dict(line.split(": ", 1) for line in rust.splitlines() if ": " in line)
    host = fields["host"]
    if host not in TARGET_CPU:
        raise ValueError(f"Unsupported native release target {host}")
    suffix = ".exe" if "windows" in host else ""
    bundled = (Path(command_text("rustc", "--print", "target-libdir")).parent
               / "bin" / f"llvm-profdata{suffix}")
    profdata = os.getenv("LLVM_PROFDATA") or str(bundled)
    if not shutil.which(profdata):
        raise ValueError("Install rustup component llvm-tools-preview or set LLVM_PROFDATA")
    version = command_text(profdata, "--version")
    match = re.search(r"LLVM version (\d+)", version)
    if not match or match[1] != fields["LLVM version"].split(".")[0]:
        raise ValueError(f"Expected llvm-profdata matching rustc LLVM {fields['LLVM version']}: {version}")
    return host, suffix, rust, profdata, version


def studio_version():
    return tomllib.loads(DESKTOP.read_text(encoding="utf-8"))["package"]["version"]


def windows_resource(work):
    version = studio_version()
    numbers = tuple(int(n) for n in re.match(r"^(\d+)\.(\d+)\.(\d+)", version).groups())
    flags = "VS_FF_PRERELEASE" if "-" in version.partition("+")[0] else "0"
    (work / "ferrite-version.h").write_text(
        f'#define FERRITE_VERSION_STR "{version}"\n'
        f'#define FERRITE_VERSION_NUM {numbers[0]},{numbers[1]},{numbers[2]},0\n'
        f'#define FERRITE_FILE_FLAGS {flags}\n', encoding="ascii")
    resource = work / "ferrite.res"
    subprocess.run(["rc.exe", "/nologo", "/i", work, "/fo", resource, "ferrite.rc"],
                   cwd=ROOT / "tools/package/assets", check=True)
    return resource


def build(host, suffix, target, profile_flag, resource):
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")).resolve()
    sysroot = Path(command_text("rustc", "--print", "sysroot")).resolve()
    # The last matching prefix wins. OUT_DIR must map identically in both stages
    # even when the cargo targets are inside the checkout.
    mappings = [(ROOT, "/ferrite"), (cargo_home, "/cargo"), (sysroot, "/rust"), (target, "/ferrite-target")]
    flags = [f"-Ctarget-cpu={TARGET_CPU[host]}", profile_flag]
    flags.extend(f"--remap-path-prefix={path}={public}" for path, public in mappings)
    if "windows" in host:
        flags.append("-Ctarget-feature=+crt-static")
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_INCREMENTAL": "0",
           "CARGO_BUILD_JOBS": os.getenv("CARGO_BUILD_JOBS", "4"),
           "CARGO_PROFILE_RELEASE_OPT_LEVEL": str(OPT_LEVEL), "CARGO_PROFILE_RELEASE_LTO": "fat",
           "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1", "CARGO_PROFILE_RELEASE_PANIC": "unwind",
           "CARGO_PROFILE_RELEASE_DEBUG": "false", "CARGO_PROFILE_RELEASE_STRIP": "symbols",
           "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    common = ["--locked", "--release", "--target", host]
    # An explicit target keeps host proc macros and build scripts uninstrumented.
    subprocess.run(["cargo", "rustc", *common, "--manifest-path", DESKTOP, "--bin", "ferrite", "--features", "llvm-static",
                    *(["--", "-C", f"link-arg={resource}"] if resource else [])],
                   env=env, cwd=ROOT, check=True)
    selectors = [item for package, name in TOOLS.items() for item in ("-p", package, "--bin", name)]
    subprocess.run(["cargo", "build", *common, *selectors], env=env, cwd=ROOT, check=True)
    return {name: target / host / "release" / (name + suffix) for name in NAMES}


def train_lsp(binary, game, env):
    source = game / "main.c"
    requests = [
        {"id": 1, "method": "initialize", "params": {"processId": None, "rootUri": game.as_uri(),
                                                       "capabilities": {}}},
        {"method": "initialized", "params": {}},
        {"method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": source.as_uri(), "languageId": "c", "version": 1,
            "text": source.read_text(encoding="utf-8")}}},
        {"id": 2, "method": "textDocument/documentSymbol", "params": {"textDocument": {"uri": source.as_uri()}}},
        {"id": 3, "method": "shutdown"}, {"method": "exit"},
    ]
    with subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as server:
        timer = Timer(120, server.kill)
        timer.start()
        try:
            for request in requests:
                data = json.dumps({"jsonrpc": "2.0", **request}).encode()
                server.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
                server.stdin.flush()
                if "id" not in request:
                    continue
                while True:
                    length = None
                    for line in iter(server.stdout.readline, b"\r\n"):
                        if not line:
                            raise RuntimeError("Language server closed before replying")
                        if line.lower().startswith(b"content-length:"):
                            length = int(line.split(b":", 1)[1])
                    if length is None:
                        raise RuntimeError("Language server reply has no Content-Length")
                    message = json.loads(server.stdout.read(length))
                    if message.get("id") == request["id"]:
                        if "error" in message or (request["id"] == 2 and not message.get("result")):
                            raise RuntimeError(f"Language server failed {request['method']}: {message}")
                        break
            if server.wait() != 0:
                raise RuntimeError("Language server failed its shutdown handshake")
        finally:
            timer.cancel()
            if server.poll() is None:
                server.kill()


def train(binaries, work, ui):
    games = work / "games"
    for relative in ("showcase", "kit", "cinder-convoy", "anthology/bare48"):
        shutil.copytree(ROOT / "games" / relative, games / relative,
                        ignore=shutil.ignore_patterns("build", "release"))
    private = {}
    for name in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR",
                 "APPDATA", "LOCALAPPDATA"):
        directory = work / name.lower()
        directory.mkdir(mode=0o700)
        private[name] = str(directory)
    raw = work / "raw"
    for name in NAMES:
        (raw / name).mkdir(parents=True)

    def env(name):
        return {**os.environ, **private, "LLVM_PROFILE_FILE": str(raw / name / "%m-%p.profraw")}

    for project in ("kit/demo", "kit/demo-c", "kit/demo-bas", "cinder-convoy"):
        subprocess.run([binaries["zxc"], "build", games / project], env=env("zxc"), check=True)
    studio = [binaries["ferrite"], "--no-audio", "--config", work / "studio.toml"]
    subprocess.run([*studio, "--test-llvm"], env=env("ferrite"), check=True, timeout=120)
    subprocess.run([*studio, "--test-project", games / "showcase"], env=env("ferrite"), check=True)
    subprocess.run([*studio, "--playtest", games / "showcase", "--runs", "2", "--minutes", "1",
                    "--seed", "42", "--machines", "48k,128k", "--threads", "2", "--out", work / "replay"],
                   env=env("ferrite"), check=True)
    if ui:
        for model, filt, tape in (("48k", "sharp", "cinder-convoy/build/cinder.tap"),
                                  ("128k", "crt", "showcase/glimmerwood.tap")):
            subprocess.run([*studio, "--headless", "--test-ui", "--model", model, "--filter", filt,
                            "--frames", "300", "--size", "1280x800", "--screenshot", work / f"studio-{model}.png",
                            games / tape], env=env("ferrite"), check=True)
    cinder = games / "cinder-convoy"
    subprocess.run([sys.executable, cinder / "playthrough.py", "--mcp", binaries["ferrite-mcp"]],
                   env=env("ferrite-mcp"), check=True, timeout=300)
    train_lsp(binaries["zx-lang-server"], cinder, env("zx-lang-server"))
    return raw


def release(work, output, ui, provision_llvm):
    if provision_llvm:
        prefix = work / "llvm"
        llvm_sdk.build(prefix, os.environ.get("FERRITE_LLVM_ARCHIVE"))
        os.environ["LLVM_SYS_221_PREFIX"] = str(prefix)
    if not os.environ.get("LLVM_SYS_221_PREFIX"):
        raise ValueError("Use --build-llvm or set LLVM_SYS_221_PREFIX to the static release SDK")
    notices = llvm_sdk.inspect_sdk(Path(os.environ["LLVM_SYS_221_PREFIX"]))
    host, suffix, rust, profdata, llvm_version = toolchain()
    resource = windows_resource(work) if suffix else None
    target = work / "generate"
    started = time.monotonic()
    generating = build(host, suffix, target, f"-Cprofile-generate={work / 'instrumentation'}", resource)
    trained_at = time.monotonic()
    raw = train(generating, work, ui)
    profiles = []
    counts = {}
    for name in NAMES:
        files = [p for p in sorted((raw / name).glob("*.profraw")) if p.stat().st_size]
        if not files:
            raise ValueError(f"No profiling counters recorded for {name}")
        counts[name] = len(files)
        profiles.extend(files)
    merged = work / "merged.profdata"
    subprocess.run([profdata, "merge", "--failure-mode=any", "-o", merged, *profiles], check=True)
    summary = command_text(profdata, "show", merged)
    if not re.search(r"Total functions:\s*[1-9]", summary):
        raise ValueError(f"Empty instrumentation profile: {summary}")
    shutil.rmtree(target)
    using_at = time.monotonic()
    final = build(host, suffix, work / "use", f"-Cprofile-use={merged}", resource)

    subprocess.run([final["ferrite"], "--test-llvm"], check=True, timeout=120)
    seconds = {"instrumented_build": round(trained_at - started, 2),
               "train_and_merge": round(using_at - trained_at, 2),
               "profile_use_build": round(time.monotonic() - using_at, 2)}
    info = {"version": studio_version(), "target": host, "rustc": rust, "cargo": command_text("cargo", "--version"),
            "studio_llvm": {"version": llvm_sdk.VERSION, "link": "static", "notice_sha256": digest(notices)},
            "llvm_profdata": llvm_version, "target_cpu": TARGET_CPU[host], "opt_level": OPT_LEVEL, "lto": "fat",
            "codegen_units": 1, "panic": "unwind", "strip": "symbols", "static_msvc_crt": bool(suffix),
            "lock_sha256": {str(p.relative_to(ROOT).as_posix()): digest(p)
                            for p in (ROOT / "Cargo.lock", DESKTOP.with_name("Cargo.lock"))},
            "ui_training": ui, "stage_seconds": seconds, "raw_profiles": counts, "profile_summary": summary,
            "profile_sha256": digest(merged), "binary_sha256": {p.name: digest(p) for p in final.values()}}
    # Stage together; interrupted builds cannot leave an apparently complete output directory.
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "bin"
        stage.mkdir()
        shutil.copyfile(notices, stage / llvm_sdk.NOTICE)
        for binary in final.values():
            shutil.copy2(binary, stage / binary.name)
        (stage / "build-info.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
        stage.rename(output)
    print(f"Built {host} release executables in {output}", flush=True)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--output", required=True, type=Path, help="new directory for executables and build-info.json")
    cli.add_argument("--work-dir", type=Path, help="use a new directory and keep the profile, logs and final target")
    cli.add_argument("--build-llvm", action="store_true", help="build the pinned static LLVM SDK for this host")
    cli.add_argument("--train-ui", action="store_true", help="also train the rendering path; requires working Vulkan")
    args = cli.parse_args()
    output = args.output.resolve()
    if output.exists():
        cli.error(f"output already exists: {output}")
    if args.work_dir:
        work = args.work_dir.resolve()
        if work == output or work in output.parents or output in work.parents:
            cli.error("--work-dir and --output must be separate directories")
        work.mkdir(parents=True)
        context = nullcontext(work)
    else:
        context = tempfile.TemporaryDirectory(prefix="ferrite-pgo-")
    with context as work:
        release(Path(work).resolve(), output, args.train_ui, args.build_llvm)


if __name__ == "__main__":
    main()
