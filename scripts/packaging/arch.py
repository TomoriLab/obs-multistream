"""Package a native Arch Linux or Arch Linux ARM release without installing it."""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

from scripts.packaging.templates import TEMPLATES, load_spec, manifest, render, values

ARCH = TEMPLATES / "arch"


def stage_sources(bundle: Path, source: Path, epoch: int, spec: dict, context: dict) -> str:
    """Supply a single local makepkg source with no host paths or ownership metadata."""
    linux = spec["platform"]["linux"]
    delivery = spec["delivery"]
    binaries = (linux["module"], linux["helper"])
    notices = [
        *delivery["notices"],
        delivery["combined_license"],
        delivery["dependencies"],
        delivery["source_info"],
    ]
    paths = (*binaries, *(f"{linux['resources']}/{name}" for name in notices))
    inputs = set()
    if bundle.is_symlink():
        raise ValueError("the staged Linux bundle cannot be a symlink")
    for path in bundle.rglob("*"):
        if path.is_symlink():
            raise ValueError("the staged Linux bundle cannot contain symlinks")
        if not path.is_dir():
            inputs.add(path.relative_to(bundle).as_posix())
    if inputs != set(paths):
        raise ValueError("expected only the staged Linux binaries and notices")

    with tarfile.open(source, "w") as archive:
        for name in paths:
            path = bundle / name
            if not path.is_file() or not path.stat().st_size:
                raise ValueError(f"expected a regular nonempty input: {name}")
            with path.open("rb") as stream:
                if name in binaries:
                    header = stream.read(20)
                    machine = int(context["ELF_MACHINE"]).to_bytes(2, "little")
                    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != machine:
                        raise ValueError(f"expected an {context['ARCH']} ELF binary: {name}")
                    stream.seek(0)
                info = tarfile.TarInfo(name)
                info.size = os.fstat(stream.fileno()).st_size
                info.mtime = epoch
                archive.addfile(info, stream)
    with source.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build_arch(bundle: Path, dest: Path, version: str, epoch: int) -> None:
    """Run makepkg as the current unprivileged user with no package installation."""
    context = values(version)
    spec = manifest(version)
    settings = load_spec(ARCH / "package.toml", context)
    if os.path.lexists(dest):
        raise FileExistsError(f"output path already exists: {dest}")
    if os.geteuid() == 0:
        raise PermissionError("makepkg requires an unprivileged user")

    # makepkg records the real working directory and pacman inventory in .BUILDINFO.
    with tempfile.TemporaryDirectory(prefix="arch-", dir="/tmp") as temporary:
        work = Path(temporary)
        source = work / (spec["platform"]["linux"]["bundle"] + ".tar")
        context["SHA256"] = stage_sources(bundle, source, epoch, spec, context)
        recipe = render(ARCH / "PKGBUILD.in", context)
        (work / "PKGBUILD").write_text(recipe, encoding="utf-8")
        config = work / "makepkg.conf"
        config.write_text(settings["makepkg_config"], encoding="utf-8")
        (work / "db").mkdir()
        pacman = work / "pacman"
        pacman.write_text(render(ARCH / "pacman.in", context), encoding="utf-8")
        pacman.chmod(0o700)
        subprocess.run(
            ["makepkg", "--config", config, "--nodeps", "--nosign", "--nocolor"],
            cwd=work,
            env={
                "PATH": "/usr/bin:/bin",
                "HOME": str(work),
                "TMPDIR": str(work),
                "LC_ALL": "C",
                "PACMAN": str(pacman),
                "PACKAGER": context["MAINTAINER"],
                "SOURCE_DATE_EPOCH": str(epoch),
            },
            check=True,
        )
        archive = work / spec["platform"]["linux"]["arch"]
        # Publish exclusively even when /tmp and the destination are separate filesystems.
        with tempfile.NamedTemporaryFile(dir=dest.parent) as staging:
            with archive.open("rb") as stream:
                shutil.copyfileobj(stream, staging)
            staging.flush()
            os.fchmod(staging.fileno(), 0o644)
            os.link(staging.name, dest)
