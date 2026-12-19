#!/usr/bin/env python3
"""Build native OBS deployment packages and a corresponding source archive."""

import argparse
from contextlib import ExitStack
import gzip
import hashlib
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import time
import zipfile

from . import stage
from .notices import write_notices
from .templates import (
    ROOT,
    TEMPLATES,
    PROJECT,
    machine_arch,
    manifest,
    render,
    values,
    workspace_version,
)

SPEC = manifest(workspace_version())
DELIVERY = SPEC["delivery"]


def check_host(system: str, machine: str) -> None:
    if (
        system not in SPEC["platform"]
        or machine_arch(machine) not in SPEC["platform"][system]["machines"]
    ):
        raise ValueError(f"unsupported packaging host: {system}/{machine}")


def check_toolchain(target: str) -> None:
    host = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True)
    if f"host: {target}" not in host.splitlines() or os.environ.get("CARGO_BUILD_TARGET"):
        raise ValueError(f"build natively on {target} with CARGO_BUILD_TARGET unset")


def entries(bundle: Path, system: str):
    layout = SPEC["platform"][system]
    if bundle.name != layout["bundle"]:
        raise ValueError("unexpected plugin root")
    binaries = {Path(layout["bin"]) / layout[key] for key in ("module", "helper")}
    resources = DELIVERY["notices"] + [
        DELIVERY[k] for k in ("combined_license", "dependencies", "source_info")
    ]
    required = binaries | {Path(layout["resources"]) / name for name in resources}
    required.update(Path(name) for name in layout.get("metadata", []))
    parents = {parent for path in required for parent in path.parents}
    files = []
    pending = [bundle]
    while pending:
        item = pending.pop()
        attributes = item.lstat()
        directory = stat.S_ISDIR(attributes.st_mode)
        relative = item.relative_to(bundle)
        # Validate directories before descending so a junction never becomes part of an archive.
        if (
            not (directory or stat.S_ISREG(attributes.st_mode))
            or (os.name == "nt" and attributes.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
            or relative not in (parents if directory else required)
        ):
            raise ValueError(f"unexpected entry in deployment bundle: {item.name}")
        if directory:
            pending.extend(sorted(item.iterdir(), key=lambda p: p.name, reverse=True))
        else:
            required.remove(relative)
        mode = 0o755 if directory or relative in binaries else 0o644
        files.append((item, item.relative_to(bundle.parent).as_posix(), directory, mode))
    if required:
        raise ValueError("deployment bundle is incomplete")
    return files


def write_archive(bundle: Path, dest: Path, system: str, epoch: int) -> None:
    files = entries(bundle, system)
    if dest.name.endswith(".tar.gz"):
        with dest.open("xb") as raw, gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
            with tarfile.open(mode="w", fileobj=gz) as archive:
                for item, name, directory, mode in files:
                    member = tarfile.TarInfo(name)
                    member.mode, member.mtime = mode, epoch
                    if directory:
                        member.type = tarfile.DIRTYPE
                        archive.addfile(member)
                    else:
                        with ExitStack() as stack:
                            stream = stage.open_input(stack, item)
                            member.size = os.fstat(stream.fileno()).st_size
                            archive.addfile(member, stream)
    elif dest.suffix == ".zip":
        # ZIP's earliest DOS timestamp is 1980-01-01. Encode Unix permissions even on Windows.
        timestamp = time.gmtime(max(epoch, 315532800))[:6]
        with zipfile.ZipFile(dest, "x", compression=zipfile.ZIP_DEFLATED) as archive:
            for item, name, directory, mode in files:
                entry = zipfile.ZipInfo(name + ("/" if directory else ""), timestamp)
                entry.create_system = 3
                kind = stat.S_IFDIR if directory else stat.S_IFREG
                entry.external_attr = ((kind | mode) << 16) | (0x10 if directory else 0)
                if directory:
                    archive.writestr(entry, b"")
                else:
                    entry.compress_type = zipfile.ZIP_DEFLATED
                    with ExitStack() as stack, archive.open(entry, "w") as output:
                        source = stage.open_input(stack, item)
                        shutil.copyfileobj(source, output, length=1024 * 1024)
    else:
        raise ValueError("unsupported deployment archive type")


def source_archive(dest: Path, revision: str) -> None:
    # Use only files recorded in the source commit. This excludes credentials and build directories.
    with tempfile.TemporaryFile() as raw:
        subprocess.run(
            [
                "git",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.eol=lf",
                "-c",
                "tar.umask=0022",
                "archive",
                "--format=tar",
                f"--prefix={DELIVERY['source_root']}/",
                revision,
            ],
            cwd=ROOT,
            check=True,
            stdout=raw,
        )
        raw.seek(0)
        with (
            dest.open("xb") as output,
            gzip.GzipFile(filename="", mode="wb", fileobj=output, mtime=0) as gz,
        ):
            shutil.copyfileobj(raw, gz, length=1024 * 1024)


def checksums(directory: Path) -> None:
    lines = []
    for path in sorted(directory.iterdir()):
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"unexpected distribution entry: {path.name}")
        with path.open("rb") as stream:
            lines.append(f"{hashlib.file_digest(stream, 'sha256').hexdigest()}  {path.name}\n")
    with (directory / DELIVERY["checksums"]).open("x", encoding="ascii", newline="\n") as stream:
        stream.writelines(lines)


def prepare(work: Path, target: Path, system: str, revision: str, epoch: int) -> Path:
    # A workspace test can replace the target directory's top-level library with a non-native build.
    subprocess.run(["cargo", "native-release", "--target-dir", target], cwd=ROOT, check=True)
    root = work / "stage"
    stage.stage(root, system, target / "release", epoch)
    layout = SPEC["platform"][system]
    bundle = root / layout["bundle"]
    data = bundle / layout["resources"]
    license_name = DELIVERY["combined_license"]
    shutil.copyfile(ROOT / "LICENSES" / license_name, data / license_name)
    write_notices(data / DELIVERY["dependencies"], layout["target"])
    context = values(workspace_version())
    context.update(REVISION=revision, SOURCE_ARCHIVE=DELIVERY["source"])
    (data / DELIVERY["source_info"]).write_text(
        render(TEMPLATES / "SOURCE.txt.in", context), encoding="utf-8", newline="\n"
    )
    if system == "macos":
        from .macos import prepare_bundle

        prepare_bundle(bundle, target)
    return bundle


def build(output: Path, target: Path, system: str, revision: str, epoch: int) -> None:
    if os.path.lexists(output):
        raise FileExistsError(f"output already exists: {output}")
    if not re.fullmatch(r"[a-f0-9]{40}", revision):
        raise ValueError("expected a full Git commit hash")
    version = workspace_version()
    layout = SPEC["platform"][system]
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as directory:
        work = Path(directory)
        bundle = prepare(work, target, system, revision, epoch)
        files = work / "files"
        files.mkdir()
        write_archive(bundle, files / layout["archive"], system, epoch)
        if system == "linux":
            from .arch import build_arch
            from .debian import build_deb
            from .rpm import build_rpm

            build_deb(bundle, files / layout["debian"], version, epoch)
            build_rpm(bundle, files / layout["rpm"], version, epoch)
            build_arch(bundle, files / layout["arch"], version, epoch)
        elif system == "windows":
            from .windows import build_installer

            build_installer(bundle, files / layout["installer"], version)
        elif system == "macos":
            from .macos import build_pkg

            build_pkg(bundle, files / layout["installer"], version)
        else:
            raise ValueError(f"unsupported platform: {system}")
        source_archive(files / DELIVERY["source"], revision)
        checksums(files)
        # Claim the requested directory only after every package has been built successfully.
        output.mkdir()
        for path in sorted(files.iterdir()):
            path.rename(output / path.name)


def release_epoch(revision: str) -> int:
    if "SOURCE_DATE_EPOCH" in os.environ:
        return stage.source_date_epoch()
    return int(
        subprocess.check_output(["git", "show", "-s", "--format=%ct", revision], text=True, cwd=ROOT)
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target-dir", type=Path, default=ROOT / "target")
    parser.add_argument("--output", type=Path, required=True, help="fresh distribution directory")
    args = parser.parse_args()
    try:
        system = stage.detect_platform()
        check_host(system, platform.machine())
        check_toolchain(SPEC["platform"][system]["target"])
        if system == "macos":
            os.environ["MACOSX_DEPLOYMENT_TARGET"] = PROJECT["MIN_MACOS"]
        if subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=no"], cwd=ROOT):
            raise ValueError("commit tracked changes before packaging the matching source")
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, cwd=ROOT).strip()
        build(
            args.output.absolute(),
            args.target_dir.resolve(),
            system,
            revision,
            release_epoch(revision),
        )
    except (OSError, ValueError, subprocess.CalledProcessError, tarfile.TarError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
