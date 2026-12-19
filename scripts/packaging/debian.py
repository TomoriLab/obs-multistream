"""Render Debian metadata and package the prebuilt Linux artifacts."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from scripts.packaging.templates import TEMPLATES, load_spec, manifest, render, safe_path, values


def shared_dependencies(
    work: Path, binaries: tuple[Path, Path], host: str, sdk_libdir: str, env: dict[str, str]
) -> str:
    # The extracted OBS SDK has no dpkg records. The host supplies both libraries,
    # so apply the OBS version constraints separately from the system dependencies.
    command = ["dpkg-shlibdeps", "-O", f"-x{host}"]
    for prefix in os.environ.get("CMAKE_PREFIX_PATH", "").split(os.pathsep):
        if prefix:
            command.append(f"-l{Path(prefix).resolve() / sdk_libdir}")
    command.extend(str(path.relative_to(work)) for path in binaries)
    output = subprocess.check_output(command, cwd=work, env=env, text=True)
    for line in output.splitlines():
        if line.startswith("shlibs:Depends="):
            return line.removeprefix("shlibs:Depends=")
    raise ValueError("dpkg-shlibdeps returned no shared library dependencies")


def build_deb(bundle: Path, dest: Path, version: str, epoch: int) -> None:
    """Package a validated staged Linux bundle without modifying it or replacing dest."""
    context = values(version)
    if os.path.lexists(dest):
        raise FileExistsError(f"output path already exists: {dest}")
    if bundle.is_symlink() or any(path.is_symlink() for path in bundle.rglob("*")):
        raise ValueError("Debian staging does not allow symlinks")
    templates = TEMPLATES / "debian"
    spec = load_spec(templates / "package.toml", context)
    context.update(spec["control"])
    platform = manifest(version)["platform"]["linux"]
    layout = {key: safe_path(value) for key, value in spec["install"].items()}
    modes = spec["modes"]

    with tempfile.TemporaryDirectory(dir=dest.parent) as temporary:
        work = Path(temporary)
        # Always inspect the native package database, even in a caller's cross-build shell.
        env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(work),
            "TMPDIR": str(work),
            "LC_ALL": "C",
            "SOURCE_DATE_EPOCH": str(epoch),
        }
        debian = work / "debian"
        root = debian / safe_path(context["NAME"])
        plugins = root / layout["plugins"]
        plugins.mkdir(parents=True)
        module, settings = plugins / platform["module"], plugins / platform["helper"]
        machine = int(context["ELF_MACHINE"]).to_bytes(2, "little")
        for binary in (module, settings):
            source = bundle / binary.name
            with source.open("rb") as stream:
                header = stream.read(20)
            # Check the ELF class, byte order and machine before labeling the binaries.
            if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != machine:
                raise ValueError(f"expected an {context['DEB_ARCH']} ELF binary: {source}")
            shutil.copyfile(source, binary)

        data = root / layout["data"]
        shutil.copytree(bundle / platform["resources"], data)
        copyright_file = root / layout["copyright"]
        copyright_file.parent.mkdir(parents=True)
        with copyright_file.open("xb") as output:
            for notice in spec["copyright"]["notices"]:
                with (data / safe_path(notice)).open("rb") as stream:
                    shutil.copyfileobj(stream, output)
                output.write(b"\n")

        size = sum(
            1 if path.is_dir() else (path.stat().st_size + 1023) // 1024 for path in root.rglob("*")
        )
        control = root / "DEBIAN/control"
        control.parent.mkdir()
        for template, name in (("source-control.in", "control"), ("shlibs.local.in", "shlibs.local")):
            (debian / name).write_text(render(templates / template, context), encoding="utf-8")
        context["SIZE"] = str(size)
        context["SHARED"] = shared_dependencies(
            work, (module, settings), context["HOST"], spec["build"]["sdk_libdir"], env
        )
        control.write_text(render(templates / "control.in", context), encoding="utf-8")
        for path in [root, *root.rglob("*")]:
            kind = "directory" if path.is_dir() else "executable" if path == settings else "regular"
            path.chmod(modes[kind])
            os.utime(path, (epoch, epoch))

        archive = work / dest.name
        subprocess.run(
            [
                "dpkg-deb",
                "--root-owner-group",
                "--threads-max=1",
                "-Zxz",
                "-z6",
                "--build",
                root,
                archive,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            env=env,
        )
        archive.chmod(0o644)
        # dpkg-deb overwrites its destination, so publish the completed file exclusively.
        os.link(archive, dest)
