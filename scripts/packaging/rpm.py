"""Package prebuilt Linux artifacts in an isolated rpmbuild tree."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from scripts.packaging.templates import TEMPLATES, load_spec, manifest, render, safe_path, values


def build_rpm(bundle: Path, dest: Path, version: str, epoch: int) -> None:
    """Build a single RPM for a native OBS installation."""
    context = values(version)
    if os.path.lexists(dest):
        raise FileExistsError(f"output path already exists: {dest}")
    templates = TEMPLATES / "rpm"
    spec = load_spec(templates / "package.toml", context)
    platform = manifest(version)["platform"]["linux"]
    context.update(
        MODULE=platform["module"], SETTINGS=platform["helper"], RESOURCES=platform["resources"]
    )
    build = spec["build"]
    template = templates / safe_path(build["template"])

    # rpmbuild expands percent sequences in paths. Keep all caller paths out of the spec.
    with tempfile.TemporaryDirectory(prefix="rpmbuild-", dir="/tmp") as temporary:
        work = Path(temporary)
        # A fresh Ubuntu image may have no RPM database and no writable global lock.
        database = work / "rpmdb"
        database.mkdir(mode=0o700)
        source = work / "SOURCES" / safe_path(context["NAME"])
        if bundle.is_symlink():
            raise ValueError("RPM staging does not allow symlinks")
        shutil.copytree(bundle, source, symlinks=True)
        for path in [source, *source.rglob("*")]:
            if path.is_symlink():
                raise ValueError("RPM staging does not allow symlinks")
            os.utime(path, (epoch, epoch))
        machine = int(context["ELF_MACHINE"]).to_bytes(2, "little")
        for binary in (source / context["MODULE"], source / context["SETTINGS"]):
            with binary.open("rb") as stream:
                header = stream.read(20)
            if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != machine:
                raise ValueError(f"expected an {context['ARCH']} ELF binary: {binary.name}")
            binary.chmod(0o755)

        rendered = work / template.stem
        rendered.write_text(render(template, context), encoding="utf-8")
        subprocess.run(
            [
                "rpmbuild",
                "--quiet",
                "--noplugins",
                "--target",
                context["ARCH"],
                "--rcfile",
                build["rpmrc"],
                "--macros",
                ":".join(build["macros"]),
                "--define",
                f"_topdir {work}",
                "--define",
                f"_tmppath {work}",
                # RPM reapplies --define when --target reloads macros, but drops --dbpath.
                "--define",
                f"_dbpath {database}",
                "-bb",
                rendered.name,
            ],
            cwd=work,
            env={
                "PATH": "/usr/bin:/bin",
                "HOME": str(work),
                "XDG_CONFIG_HOME": str(work),
                "TMPDIR": str(work),
                "LC_ALL": "C",
                "SOURCE_DATE_EPOCH": str(epoch),
            },
            check=True,
        )
        archives = list((work / "RPMS").rglob("*.rpm"))
        if len(archives) != 1 or not archives[0].is_file() or archives[0].is_symlink():
            raise ValueError("expected a single regular RPM file from rpmbuild")
        # The build tree and destination can be on different filesystems.
        with tempfile.NamedTemporaryFile(dir=dest.parent) as staging:
            with archives[0].open("rb") as stream:
                shutil.copyfileobj(stream, staging)
            staging.flush()
            os.fchmod(staging.fileno(), 0o644)
            os.link(staging.name, dest)
