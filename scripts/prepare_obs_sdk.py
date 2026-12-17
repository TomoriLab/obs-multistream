#!/usr/bin/env python3
"""Prepare a verified, private OBS SDK and print CMAKE_PREFIX_PATH for the native build."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tarfile

VERSION = "33.0.3"
RELEASE = f"https://github.com/obsproject/obs-studio/releases/download/{VERSION}"
SOURCES_SHA256 = "784879e4ce0c5cc69a34bb6ae0ed7f0a7c5fad59950ba04c3b43614f1df41a0c"
UBUNTU_SHA256 = "5056f517efafcf720047fb3848e5c04398ddbd9caea548f5e2024ed32c97689a"


def run(*args, cwd=None):
    # Reserve stdout for the prefix list consumed by the next CI step.
    subprocess.run(args, cwd=cwd, check=True, stdout=sys.stderr)


def download(path: Path, digest: str) -> None:
    run(
        "curl",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--retry",
        "3",
        "--max-time",
        "600",
        "--output",
        path,
        f"{RELEASE}/{path.name}",
    )
    with path.open("rb") as artifact:
        if hashlib.file_digest(artifact, "sha256").hexdigest() != digest:
            raise ValueError(f"OBS release checksum mismatch for {path.name}")


def build_sdk(source: Path, prefix: Path, platform: str) -> list[Path]:
    # OBS's own presets pin dependency archives, Qt, SDK and compiler selections.
    macos = platform == "darwin"
    preset = "macos" if macos else "windows-x64"
    build = source / ("build_macos" if macos else "build_x64")
    options = (
        ["-DCMAKE_OSX_ARCHITECTURES=arm64", "-DCMAKE_XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED=NO"]
        if macos
        else []
    )
    run(
        "cmake",
        "--preset",
        preset,
        f"-DOBS_VERSION_OVERRIDE={VERSION}",
        "-DENABLE_CORE_MODULES=OFF",
        "-DENABLE_FRONTEND=OFF",
        "-DENABLE_SCRIPTING=OFF",
        "-DENABLE_BROWSER=OFF",
        *options,
        cwd=source,
    )
    # The frontend API is configured before the optional OBS studio interface.
    run(
        "cmake",
        "--build",
        build,
        "--config",
        "Release",
        "--parallel",
        "3",
        "--target",
        "libobs",
        "obs-frontend-api",
    )
    run(
        "cmake",
        "--install",
        build,
        "--config",
        "Release",
        "--component",
        "Development",
        "--prefix",
        prefix,
    )

    arch = "universal" if macos else "x64"
    dependencies = sorted(p for p in (source / ".deps").glob(f"obs-deps-*-{arch}") if p.is_dir())
    if len(dependencies) != 2:
        raise ValueError(f"missing OBS dependencies or Qt in {source / '.deps'}")
    return [prefix, prefix / "Frameworks", *dependencies] if macos else [prefix, *dependencies]


def prepare(directory: Path) -> list[Path]:
    directory.mkdir(parents=True, exist_ok=False)
    if sys.platform == "linux":
        # The official Ubuntu package contains headers and relocatable CMake targets.
        package = directory / f"OBS-Studio-{VERSION}-Ubuntu-26.04-x86_64.deb"
        download(package, UBUNTU_SHA256)
        run("dpkg-deb", "--extract", package, directory / "sdk")
        return [directory / "sdk" / "usr" / "local"]
    if sys.platform not in ("darwin", "win32"):
        raise ValueError(f"unsupported host: {sys.platform}")

    archive = directory / f"OBS-Studio-{VERSION}-Sources.tar.gz"
    download(archive, SOURCES_SHA256)
    with tarfile.open(archive, mode="r:gz") as bundle:
        # Ignore convenience symlinks to formatter scripts, particularly on Windows.
        files = (item for item in bundle if item.isfile() or item.isdir())
        bundle.extractall(directory, members=files, filter="data")
    source = directory / f"obs-studio-{VERSION}-sources"
    return build_sdk(source, directory / "sdk", sys.platform)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path, help="new SDK build directory")
    args = parser.parse_args()
    destination = args.output.absolute()
    if any(c in str(destination) for c in ("\n", "\r", os.pathsep)):
        parser.error("invalid character in SDK output path")
    try:
        paths = prepare(destination)
    except (OSError, subprocess.CalledProcessError, tarfile.TarError, ValueError) as error:
        parser.error(str(error))
    print(os.pathsep.join(str(path) for path in paths))


if __name__ == "__main__":
    main()
