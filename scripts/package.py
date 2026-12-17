#!/usr/bin/env python3
"""Stage OBS Multistream files in a fresh OBS 33 plugin root without installing or signing."""

import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import plistlib
import re
import shutil
import stat
import sys
import tempfile
import tomllib
from typing import BinaryIO

ROOT = Path(__file__).resolve().parent.parent
NOTICES = ("LICENSE", "THIRD_PARTY.md", "docs/ko/THIRD_PARTY.ko.md")
PLUGIN = "obs-multistream"
ARTIFACTS = {
    "linux": ("libobs_multistream_plugin.so", "obs-multistream.so"),
    "windows": ("obs_multistream_plugin.dll", "obs-multistream.dll"),
    "macos": ("libobs_multistream_plugin.dylib", "obs-multistream"),
}


def detect_platform() -> str:
    hosts = {"darwin": "macos", "win32": "windows", "linux": "linux"}
    if sys.platform not in hosts:
        raise ValueError(f"pass --platform to stage artifacts on {sys.platform}")
    return hosts[sys.platform]


def source_date_epoch() -> int:
    raw = os.environ.get("SOURCE_DATE_EPOCH", "0")
    # Reject unrepresentable timestamps before writing anything to the destination.
    if not raw.isascii() or not raw.isdigit() or int(raw) > (2**63 - 1) // 10**9:
        raise ValueError("SOURCE_DATE_EPOCH must fit a nonnegative nanosecond timestamp")
    return int(raw)


def open_input(stack: ExitStack, path: Path) -> BinaryIO:
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or not info.st_size:
        raise ValueError(f"expected a nonempty regular file: {path}")
    stream = stack.enter_context(path.open("rb"))
    if not os.path.samestat(info, os.fstat(stream.fileno())):
        raise ValueError(f"input changed while opening: {path}")
    return stream


def info_plist() -> bytes:
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["workspace"]["package"]["version"]
    if not isinstance(version, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("macOS staging requires a major.minor.patch workspace version")
    return plistlib.dumps(
        {
            "CFBundleExecutable": PLUGIN,
            "CFBundleIdentifier": "dev.tomorilab.obs-multistream",
            "CFBundleDisplayName": "OBS Multistream",
            "CFBundlePackageType": "BNDL",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
        }
    )


def set_metadata(path: Path, mode: int, epoch: int) -> None:
    if os.name == "posix":
        path.chmod(mode)
    os.utime(path, (epoch, epoch))


def stage(output: Path, platform: str, artifacts: Path, epoch: int) -> None:
    if os.path.lexists(output):
        raise FileExistsError(f"output path already exists: {output}")

    source, library = ARTIFACTS[platform]
    helper = "obs-multistream-settings" + (".exe" if platform == "windows" else "")
    with ExitStack() as stack:
        binaries = {
            library: open_input(stack, artifacts / source),
            helper: open_input(stack, artifacts / helper),
        }
        notices = {name: open_input(stack, ROOT / name) for name in NOTICES}
        output.parent.mkdir(parents=True, exist_ok=True)
        # Build privately on the destination filesystem before claiming a fresh output path.
        temporary = stack.enter_context(tempfile.TemporaryDirectory(dir=output.parent))
        if platform == "macos":
            bundle = Path(temporary) / f"{PLUGIN}.plugin"
            contents = bundle / "Contents"
            binary_dir, data_dir = contents / "MacOS", contents / "Resources"
            binary_dir.mkdir(parents=True)
            (contents / "Info.plist").write_bytes(info_plist())
        else:
            bundle = Path(temporary) / PLUGIN
            binary_dir, data_dir = bundle, bundle / "data"
        for folder, inputs in ((binary_dir, binaries), (data_dir, notices)):
            for name, stream in inputs.items():
                # Preserve the relative links between the two editions of the notices.
                path = folder / name
                path.parent.mkdir(exist_ok=True, parents=True)
                with path.open("xb") as destination:
                    shutil.copyfileobj(stream, destination, length=1024 * 1024)
        for path in [*bundle.rglob("*"), bundle]:
            executable = path.parent == binary_dir and path.name in binaries
            set_metadata(path, 0o755 if executable or path.is_dir() else 0o644, epoch)

        output.mkdir()
        bundle.rename(output / bundle.name)
        set_metadata(output, 0o755, epoch)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=Path("target"),
        help="directory containing debug/ or release/",
    )
    parser.add_argument("--profile", choices=("debug", "release"), default="release")
    parser.add_argument("--platform", choices=ARTIFACTS, help="target OS (defaults to the host)")
    parser.add_argument(
        "--output", type=Path, required=True, help="new directory to use as OBS_PLUGINS_PATH"
    )
    args = parser.parse_args()
    try:
        stage(
            args.output,
            args.platform or detect_platform(),
            args.target_dir / args.profile,
            source_date_epoch(),
        )
    except (KeyError, OSError, OverflowError, ValueError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
