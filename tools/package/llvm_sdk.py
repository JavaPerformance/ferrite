#!/usr/bin/env python3
"""Build the native, static LLVM SDK used only on Ferrite release builders."""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tarfile
import tempfile

VERSION = "22.1.8"
ARCHIVE = f"llvm-project-{VERSION}.src.tar.xz"
URL = f"https://github.com/llvm/llvm-project/releases/download/llvmorg-{VERSION}/{ARCHIVE}"
SHA512 = ("2615b20ba08534f83ab8ecc7b5ba43b5f1dfcf9cdb2534a32fcdbf0ccdd9a008b"
          "46276e45ef26ed9377f65b5e4ae89ea798f3863fd034484b5715140f3a7b35c")
NOTICE = "LLVM-NOTICES.txt"


def inspect_sdk(prefix):
    config = prefix / "bin" / ("llvm-config.exe" if os.name == "nt" else "llvm-config")

    def query(*args):
        return subprocess.check_output([config, *args], text=True, stderr=subprocess.PIPE).strip()

    if query("--version") != VERSION:
        raise ValueError(f"Expected LLVM {VERSION} in {prefix}")
    libdir = Path(query("--libdir").strip('"'))
    try:
        archives = query("--link-static", "--libnames").split()
    except subprocess.CalledProcessError as error:
        detail = error.stderr.splitlines()[0] if error.stderr else "no archive list returned"
        raise ValueError(f"Incomplete static LLVM SDK in {libdir}. {detail}") from None
    if not archives or not all((libdir / name).is_file() and name.endswith((".a", ".lib")) for name in archives):
        raise ValueError(f"Incomplete static LLVM SDK in {libdir}")
    notices = prefix / "share/ferrite" / NOTICE
    if not notices.is_file():
        raise ValueError(f"Missing {notices}. Use tools/package/llvm_sdk.py to prepare the SDK.")
    return notices


def verify_imports(imports):
    for name in imports:
        if re.search(r"(?:^|[/\\])(?:lib)?LLVM[^/\\]*(?:\.so(?:\.|$)|\.dylib$|\.dll$|\.framework/)", name, re.I):
            raise ValueError(f"Studio depends on a separately installed LLVM runtime: {name}")


def check_studio(binary):
    if binary.suffix.lower() == ".exe":
        # The Windows package is assembled on Linux and exercised on Windows.
        header = subprocess.check_output(["x86_64-w64-mingw32-objdump", "-p", binary], text=True)
        imports = re.findall(r"DLL Name: (\S+)", header)
    elif sys.platform == "darwin":
        header = subprocess.check_output(["otool", "-L", binary], text=True)
        imports = [line.strip().split(" (compatibility version")[0] for line in header.splitlines()[1:]]
    else:
        header = subprocess.check_output(["readelf", "-dW", binary], text=True)
        imports = re.findall(r"\(NEEDED\).*?\[(.*?)\]", header)
    verify_imports(imports)


def verify_notice(info, directory):
    with (directory / NOTICE).open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if info.get("studio_llvm") != {"version": VERSION, "link": "static", "notice_sha256": digest}:
        raise ValueError("LLVM version, linkage or notice differs from the release build")


def unpack(archive, work):
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha512").hexdigest() != SHA512:
            raise ValueError(f"Incorrect SHA-512 for {archive}")
    source = work / ARCHIVE.removesuffix(".tar.xz")
    with tarfile.open(archive, "r|xz") as tar:
        for member in tar:
            # Tests and unrelated front ends contain long fixture paths on Windows.
            parts = member.name.split("/")
            if (len(parts) >= 2 and parts[0] == source.name and parts[1] in ("llvm", "cmake", "third-party")
                    and parts[1:3] not in (["llvm", "test"], ["llvm", "unittests"])
                    and (member.isfile() or member.isdir())):
                tar.extract(member, work, filter="data")
    return source


def write_notices(source, output):
    license_file = source / "llvm/LICENSE.TXT"
    files = {license_file}
    for path in (source / "llvm/lib", source / "llvm/include", source / "third-party"):
        files.update(f for f in path.rglob("*") if f.is_file()
                     and re.match(r"^(license|licence|copying|notice|copyright)([.-]|$)", f.name, re.I))
    # Some vendored algorithms carry their redistribution terms in source comments.
    extra = set()
    for folder in ("llvm/lib", "llvm/include"):
        for file in (source / folder).rglob("*"):
            if file.suffix.lower() not in (".c", ".h", ".cpp", ".inc", ".hpp"):
                continue
            contents = file.read_text("utf-8", errors="replace")
            for comment in re.findall(r"/\*.*?\*/|(?:(?:^|\n)[ \t]*//[^\n]*)+", contents, re.S):
                if re.search(r"redistribution and use|permission is hereby granted|license is granted|"
                             r"permission to use, copy|this software is provided", comment, re.I):
                    extra.add(comment.strip())
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", encoding="utf-8", newline="\n") as out:
        print(f"LLVM {VERSION}\n{URL}\n", file=out)
        for file in [license_file, *sorted(files - {license_file})]:
            print(f"\n--- {file.relative_to(source).as_posix()} ---\n", file=out)
            print(file.read_text("utf-8", errors="replace").rstrip(), file=out)
        for notice in sorted(extra):
            print("\n" + notice, file=out)


def build(prefix, archive=None):
    if prefix.exists():
        inspect_sdk(prefix)
        return
    target = {"x86_64": "X86", "amd64": "X86", "arm64": "AArch64", "aarch64": "AArch64"}[platform.machine().lower()]
    prefix.parent.mkdir(parents=True, exist_ok=True)
    # Keep the install private until llvm-config can find all of its archives.
    with (tempfile.TemporaryDirectory(prefix="fllvm-") as tmp,
          tempfile.TemporaryDirectory(prefix=".fllvm-", dir=prefix.parent) as stage):
        sdk = Path(stage) / "sdk"
        work = Path(tmp)
        if not archive:
            archive = work / ARCHIVE
            subprocess.run(["curl", "--fail", "--location", "--retry", "3", "--output", archive, URL], check=True)
        source = unpack(Path(archive), work)
        options = ["BUILD_SHARED_LIBS=OFF", "LLVM_BUILD_LLVM_DYLIB=OFF", "LLVM_LINK_LLVM_DYLIB=OFF",
                   "LLVM_BUILD_LLVM_C_DYLIB=OFF",
                   "LLVM_INCLUDE_TESTS=OFF", "LLVM_INCLUDE_BENCHMARKS=OFF", "LLVM_INCLUDE_EXAMPLES=OFF",
                   "LLVM_INCLUDE_RUNTIMES=OFF", "LLVM_ENABLE_ZLIB=OFF", "LLVM_ENABLE_ZSTD=OFF",
                   "LLVM_ENABLE_LIBXML2=OFF", "LLVM_ENABLE_LIBEDIT=OFF", "LLVM_ENABLE_FFI=OFF",
                   "LLVM_ENABLE_CURL=OFF", "LLVM_ENABLE_DIA_SDK=OFF", "LLVM_ENABLE_BINDINGS=OFF",
                   "LLVM_ENABLE_TERMINFO=OFF", "LLVM_ENABLE_LIBPFM=OFF", "LLVM_ENABLE_Z3_SOLVER=OFF",
                   "LLVM_DISTRIBUTION_COMPONENTS=llvm-config;llvm-libraries;llvm-headers",
                   f"LLVM_TARGETS_TO_BUILD={target}", f"CMAKE_INSTALL_PREFIX={sdk.as_posix()}",
                   "CMAKE_BUILD_TYPE=Release"]
        if os.name == "nt":
            options.extend(["CMAKE_C_COMPILER=cl", "CMAKE_CXX_COMPILER=cl", "LLVM_USE_CRT_RELEASE=MT",
                            "CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded"])
        subprocess.run(["cmake", "-S", source / "llvm", "-B", work / "b", "-G", "Ninja",
                        *["-D" + option for option in options]], check=True)
        subprocess.run(["cmake", "--build", work / "b", "--target", "install-distribution",
                        "--parallel", os.getenv("CMAKE_BUILD_PARALLEL_LEVEL", "3")], check=True)
        write_notices(source, sdk / "share/ferrite" / NOTICE)
        inspect_sdk(sdk)
        sdk.rename(prefix)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path, help="SDK directory, or Studio executable with --check-studio")
    parser.add_argument("--check-studio", action="store_true", help="check the Studio for dynamic LLVM imports")
    parser.add_argument("--archive", type=Path, help=f"local copy of {ARCHIVE}")
    args = parser.parse_args()
    if args.check_studio:
        check_studio(args.path.resolve())
    else:
        build(args.path.resolve(), args.archive)
