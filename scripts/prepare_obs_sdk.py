#!/usr/bin/env python3
"""Prepare a verified, private OBS SDK and print CMAKE_PREFIX_PATH for the native build."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tarfile

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from scripts.packaging.templates import machine_arch, values, workspace_version

VERSION = "33.0.3"
SDK_TARGETS = ("libobs", "obs-frontend-api")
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
    fields = values(workspace_version())
    if platform == "linux":
        build = source / "build_linux"
        options = [
            "-S",
            source,
            "-B",
            build,
            "-DCMAKE_BUILD_TYPE=Release",
            # Keep this private SDK independent of the compiler and linker LTO plugins.
            "-DHAS_INTERPROCEDURAL_OPTIMIZATION=OFF",
            f"-DCMAKE_INSTALL_PREFIX={prefix}",
            f"-DCMAKE_INSTALL_LIBDIR=lib/{fields['MULTIARCH']}",
            "-DENABLE_PULSEAUDIO=OFF",
            # The native shutdown test starts libobs with a private Wayland display.
            "-DENABLE_WAYLAND=ON",
        ]
    elif platform == "darwin":
        arch = "universal"
        build = source / "build_macos"
        options = [
            "--preset",
            "macos",
            "-DCMAKE_OSX_ARCHITECTURES=arm64",
            "-DCMAKE_XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED=NO",
        ]
    else:
        arch = fields["WINDOWS_ARCH"]
        build = source / f"build_{arch}"
        options = ["--preset", f"windows-{arch}"]
    run(
        "cmake",
        *options,
        f"-DOBS_VERSION_OVERRIDE={VERSION}",
        "-DENABLE_CORE_MODULES=OFF",
        "-DENABLE_FRONTEND=OFF",
        "-DENABLE_SCRIPTING=OFF",
        "-DENABLE_BROWSER=OFF",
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
        *SDK_TARGETS,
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

    if platform == "linux":
        # Missing exports would allow find_package to pick up a different system OBS.
        for target in SDK_TARGETS:
            config = prefix / "lib" / fields["MULTIARCH"] / "cmake" / target / f"{target}Config.cmake"
            if not config.is_file():
                raise ValueError(f"missing OBS SDK export: {config}")
        return [prefix]

    dependencies = sorted(p for p in (source / ".deps").glob(f"obs-deps-*-{arch}") if p.is_dir())
    qt_count = sum(path.name.startswith("obs-deps-qt6-") for path in dependencies)
    if len(dependencies) != 2 or qt_count != 1:
        raise ValueError(f"missing OBS dependencies or Qt in {source / '.deps'}")
    return (
        [prefix, prefix / "Frameworks", *dependencies]
        if platform == "darwin"
        else [prefix, *dependencies]
    )


def prepare(directory: Path) -> list[Path]:
    arch = machine_arch()
    if sys.platform not in ("linux", "darwin", "win32") or (
        sys.platform == "darwin" and arch != "aarch64"
    ):
        raise ValueError(f"unsupported host: {sys.platform} {arch}")
    directory.mkdir(parents=True, exist_ok=False)
    if sys.platform == "linux" and arch == "x86_64":
        # The official Ubuntu package contains headers and relocatable CMake targets.
        package = directory / f"OBS-Studio-{VERSION}-Ubuntu-26.04-x86_64.deb"
        download(package, UBUNTU_SHA256)
        run("dpkg-deb", "--extract", package, directory / "sdk")
        return [directory / "sdk" / "usr" / "local"]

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
