"""Check the exact release set on the runner that assembled it."""

import argparse
from contextlib import ExitStack
import hashlib
import os
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import sys
import tarfile
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from scripts.packaging import stage, templates
from scripts.packaging.templates import ROOT


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_checksums(folder, expected):
    files = list(folder.iterdir())
    if any(not p.is_file() or p.is_symlink() or not p.stat().st_size for p in files):
        raise ValueError("distribution contains a non-file or empty entry")
    if {p.name for p in files} != expected | {"SHA256SUMS"}:
        raise ValueError("distribution file set does not match the target")
    checks = [f"{sha256(folder / name)}  {name}" for name in sorted(expected)]
    if (folder / "SHA256SUMS").read_text("ascii").splitlines() != checks:
        raise ValueError("distribution checksum mismatch")


def extract_portable(archive, output, expected):
    """Validate the complete manifest before writing, including Unix modes stored in ZIP."""
    directories = {str(p.as_posix()) for f in expected for p in Path(f).parents if p != Path(".")}
    with ExitStack() as stack:
        if archive.suffix == ".zip":
            reader = stack.enter_context(zipfile.ZipFile(archive))
            members = [(m.filename, m.external_attr >> 16, m) for m in reader.infolist()]
            open_member = reader.open
        else:
            reader = stack.enter_context(tarfile.open(archive, "r:gz"))
            members = [
                (m.name, m.mode | (stat.S_IFREG if m.isfile() else stat.S_IFDIR if m.isdir() else 0), m)
                for m in reader.getmembers()
            ]
            open_member = reader.extractfile
        seen = set()
        files = {}
        for raw, mode, entry in members:
            name = raw.removesuffix("/")
            templates.safe_path(name)
            if name in seen:
                raise ValueError("duplicate archive member")
            seen.add(name)
            if name in directories and stat.S_ISDIR(mode) and stat.S_IMODE(mode) == 0o755:
                continue
            if not stat.S_ISREG(mode) or expected.get(name) != stat.S_IMODE(mode):
                raise ValueError(f"unexpected archive entry or permissions: {name}")
            files[name] = entry
        if files.keys() != expected.keys():
            raise ValueError("missing archive member")
        output.mkdir()
        for name, entry in files.items():
            file = output / name
            file.parent.mkdir(parents=True, exist_ok=True)
            with open_member(entry) as source, file.open("xb") as destination:
                shutil.copyfileobj(source, destination)
            if not file.stat().st_size:
                raise ValueError(f"empty payload file: {name}")
            if os.name == "posix":
                file.chmod(expected[name])


def check_source(archive, prefix):
    # Git records executable flags and blob IDs even when the checkout uses Windows line endings.
    records = subprocess.check_output(["git", "ls-tree", "-rz", "HEAD"], cwd=ROOT).split(b"\0")
    expected = {}
    for item in filter(None, records):
        header, path = item.split(b"\t", 1)
        mode, kind, digest = header.split()
        if kind != b"blob" or mode not in (b"100644", b"100755"):
            raise ValueError("unexpected link or submodule in source")
        expected[f"{prefix}/{path.decode()}"] = (mode == b"100755", digest)
    with tarfile.open(archive) as source:
        for member in source:
            templates.safe_path(member.name)
            if member.isdir() and member.name.split("/")[0] == prefix:
                continue
            if not member.isfile() or member.name not in expected:
                raise ValueError(f"unexpected source: {member.name}")
            executable, digest = expected.pop(member.name)
            with source.extractfile(member) as stream:
                blob = f"blob {member.size}\0".encode() + stream.read()
            if hashlib.sha1(blob, usedforsecurity=False).hexdigest().encode() != digest or (
                bool(member.mode & 0o111) != executable
            ):
                raise ValueError(f"source differs from commit: {member.name}")
    if expected:
        raise ValueError("incomplete source package")


def verify(folder, output):
    system = stage.detect_platform()
    spec = templates.manifest(templates.workspace_version())
    delivery = spec["delivery"]
    layout = spec["platform"][system]
    native = ["debian", "rpm", "arch"] if system == "linux" else ["installer"]
    expected = {layout[name] for name in native + ["archive"]} | {delivery["source"]}
    verify_checksums(folder, expected)
    check_source(folder / delivery["source"], delivery["source_root"])
    base = Path(layout["bundle"])
    binaries = base / layout["bin"]
    data = base / layout["resources"]
    resources = delivery["notices"] + [
        delivery[k] for k in ("source_info", "combined_license", "dependencies")
    ]
    files = {(data / file).as_posix(): 0o644 for file in resources}
    for key in ("module", "helper"):
        files[(binaries / layout[key]).as_posix()] = 0o755
    if system == "macos":
        files.update(
            {
                (base / f"Contents/{file}").as_posix(): 0o644
                for file in ("Info.plist", "_CodeSignature/CodeResources")
            }
        )
    extract_portable(folder / layout["archive"], output, files)
    for notice in delivery["notices"]:
        if sha256(ROOT / notice) != sha256(output / data / notice):
            raise ValueError(f"notice changed: {notice}")
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, cwd=ROOT).strip()
    if revision not in (output / data / delivery["source_info"]).read_text("utf-8"):
        raise ValueError("mismatched source revision")
    if layout["target"] not in (output / data / delivery["dependencies"]).read_text("utf-8"):
        raise ValueError("wrong dependency notices for this target")

    module = output / binaries / layout["module"]
    if system == "macos":
        from scripts.packaging.macos import MH_BUNDLE, MH_EXECUTE, check_macho

        info = plistlib.loads((module.parent.parent / "Info.plist").read_bytes())
        if info["CFBundlePackageType"] != "BNDL" or info["CFBundleExecutable"] != base.stem:
            raise ValueError("macOS does not identify a matching OBS bundle executable")
        check_macho(module, MH_BUNDLE)
        check_macho(module.with_name(layout["helper"]), MH_EXECUTE)
        # The end-to-end loader check uses the official OBS.app frameworks in macos.sh.
    else:
        for artifact, installed in (
            (layout["module_input"], module),
            (layout["helper"], module.with_name(layout["helper"])),
        ):
            if sha256(ROOT / "target/release" / artifact) != sha256(installed):
                raise ValueError(f"different release binary: {artifact}")
        if system == "windows":
            subprocess.run(
                [sys.executable, ROOT / "tests/obs/load.py", "--check-abi", module], check=True
            )
        else:
            for fmt in native:
                subprocess.run(
                    ["bash", ROOT / f"tests/packaging/{fmt}.sh", folder / layout[fmt], output / base],
                    check=True,
                    cwd=ROOT,
                )
    print("Verified", layout["target"], revision, "and", len(expected), "release files.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("packages", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    verify(options.packages.resolve(strict=True), options.output.absolute())
