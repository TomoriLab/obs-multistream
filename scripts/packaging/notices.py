"""Write notices for the locked runtime dependencies of the two native binaries."""

from collections.abc import Iterator
import json
import os
from pathlib import Path
import re
import stat
import subprocess
from textwrap import dedent
import tomllib
from xml.etree import ElementTree


from .templates import CONFIG, ROOT, TEMPLATES, manifest, render, values, workspace_version

SUPPLEMENTS = ROOT / "LICENSES" / "rust"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
TARGETS = {
    entry["target"]
    for arch in CONFIG["architecture"]
    for entry in manifest(workspace_version(), arch)["platform"].values()
    if arch in entry["machines"]
}
PACKAGES = tuple(manifest(workspace_version())["delivery"]["cargo_packages"])
FILE_LIMIT = 256 * 1024
TOTAL_LIMIT = 16 * 1024 * 1024
LICENSE_NAME = re.compile(r"(?:unlicen[cs]e|licen[cs]es?|copying)(?:$|[._-])", re.I)
NOTICE_NAME = re.compile(
    r"(?:authors|contributors|copyright|notices?|third[._-]party)(?:$|[._-])", re.I
)


def cargo(command: str, *args: str) -> str:
    result = subprocess.run(
        [
            "cargo",
            command,
            "--locked",
            "--offline",
            "--color",
            "never",
            "--features",
            "native",
            *args,
        ],
        cwd=ROOT,
        capture_output=True,
        encoding="utf-8",
    )
    if result.returncode:
        raise ValueError(f"offline cargo {command} failed: {result.stderr.strip()}")
    return result.stdout


def runtime_packages(target: str) -> list[dict]:
    # Metadata also resolves features enabled by tests and build scripts. Only
    # cargo tree selects the runtime edges of the two native packages together.
    tree = cargo(
        "tree",
        "--target",
        target,
        "-p",
        PACKAGES[0],
        "-p",
        PACKAGES[1],
        "--edges",
        "normal,no-proc-macro",
        "--prefix",
        "none",
        "--format",
        "{p}",
    )
    metadata = json.loads(cargo("metadata", "--filter-platform", target, "--format-version", "1"))
    selected = set()
    for line in tree.splitlines():
        if line:
            name, version, *_ = line.split(" ")
            selected.add((name, version.removeprefix("v")))

    packages = {}
    for package in metadata["packages"]:
        key = package["name"], package["version"]
        if key in selected:
            if key in packages:
                raise ValueError(f"ambiguous package source for {key}")
            packages[key] = package
    if missing := selected - packages.keys():
        raise ValueError(f"missing Cargo metadata for {sorted(missing)}")
    external = []
    for key, package in sorted(packages.items()):
        if package["source"] is None and package["id"] in metadata["workspace_members"]:
            continue
        if package["source"] != CRATES_IO:
            raise ValueError(f"unsupported package source for {key}")
        external.append(package)
    if not external or not set(PACKAGES) <= {name for name, _ in selected}:
        raise ValueError("incomplete native dependency tree")
    return external


def read_text(root: Path, path: Path) -> str:
    if not path.resolve(strict=True).is_relative_to(root.resolve(strict=True)):
        raise ValueError(f"license file outside package: {path.name}")
    info = path.lstat()
    if (
        not stat.S_ISREG(info.st_mode)
        or info.st_nlink > 1
        or not 0 < info.st_size <= FILE_LIMIT
        or (os.name == "nt" and info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    ):
        raise ValueError(f"invalid or oversized license file: {path.name}")
    with path.open("rb") as stream:
        if not os.path.samestat(info, os.fstat(stream.fileno())):
            raise ValueError(f"license file changed while opening: {path.name}")
        data = stream.read(FILE_LIMIT + 1)
    if len(data) != info.st_size or not data.strip() or b"\0" in data:
        raise ValueError(f"invalid license text: {path.name}")
    return data.decode("utf-8-sig").replace("\r\n", "\n").replace("\r", "\n").rstrip("\n")


def bundled_paths(folder: Path, wayland: bool) -> Iterator[Path]:
    # Vendor trees contain separate texts, including AWS-LC, Wayland protocols
    # and Unicode data. Exclude development fixtures and source files like copying.rs.
    info = folder.lstat()
    if not stat.S_ISDIR(info.st_mode) or (
        os.name == "nt" and info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ):
        raise ValueError(f"expected a regular package directory: {folder.name}")
    with os.scandir(folder) as entries:
        for entry in entries:
            path = Path(entry.path)
            if entry.is_symlink():
                raise ValueError(f"unexpected link inside package: {entry.name}")
            if entry.is_dir(follow_symlinks=False):
                if entry.name not in {"tests", "benches", "examples"}:
                    yield from bundled_paths(path, wayland)
            elif (
                LICENSE_NAME.match(entry.name)
                or NOTICE_NAME.match(entry.name)
                or folder.name.lower() == "licenses"
                or (wayland and path.suffix == ".xml")
            ) and path.suffix.lower() != ".rs":
                yield path


def notice_files(package: dict, supplements: list[dict]) -> Iterator[tuple[str, str]]:
    name = package["name"]
    identity = f"{name}-{package['version']}"
    root = Path(package["manifest_path"]).parent
    wayland = name.startswith("wayland-")
    paths = set(bundled_paths(root, wayland))
    if declared := package["license_file"]:
        path = root / declared
        if ".." in path.parts or not path.is_relative_to(root):
            raise ValueError(f"license file outside {identity}")
        paths.add(path)
    # FreeType's license index refers to these texts by nonstandard names.
    if name == "freetype-sys":
        paths.update(root / "freetype2/docs" / file for file in ("FTL.TXT", "GPLv2.TXT"))
    found = bool(declared)
    for path in sorted(paths, key=lambda file: file.relative_to(root).as_posix()):
        relative = path.relative_to(root)
        if LICENSE_NAME.match(relative.parts[0]):
            found = True
        text = read_text(root, path)
        if wayland and path.suffix == ".xml":
            # Wayland bindings embed protocol-specific copyright notices in XML.
            if "<!DOCTYPE" in text:
                raise ValueError(f"unexpected document type in {relative}")
            try:
                text = ElementTree.fromstring(text).findtext("copyright")
            except ElementTree.ParseError as error:
                raise ValueError(f"invalid Wayland protocol {relative}") from error
            if not text:
                continue
            text = dedent(text).strip()
        yield relative.as_posix(), text
    for entry in supplements:
        if identity in entry["crates"]:
            label = entry["source"]
            if entry.get("note"):
                label += "\n  " + entry["note"]
            yield label, read_text(SUPPLEMENTS, SUPPLEMENTS / entry["file"])
            found = True
    if not found:
        raise ValueError(f"missing license text for {identity}, review {SUPPLEMENTS / 'sources.toml'}")


def write_notices(destination: Path, target: str) -> None:
    """Create an offline, UTF-8 notice file in a fresh staging directory."""
    if target not in TARGETS:
        raise ValueError(f"unsupported native target: {target}")
    packages = runtime_packages(target)
    supplements = tomllib.loads(read_text(SUPPLEMENTS, SUPPLEMENTS / "sources.toml"))["supplement"]
    context = values(workspace_version())
    context.update(TARGET=target, PACKAGES=", ".join(PACKAGES), COUNT=str(len(packages)))
    lines = render(TEMPLATES / "THIRD_PARTY_LICENSES.txt.in", context).splitlines()
    texts = {}
    size = 0
    for package in packages:
        name, version = package["name"], package["version"]
        license_expression = package["license"]
        if license_expression:
            # Cargo also accepts the historical slash spelling of SPDX OR.
            license_expression = re.sub(r"\s*/\s*", " OR ", license_expression)
        elif package["license_file"]:
            license_expression = "See the declared license file below"
        else:
            raise ValueError(f"missing license declaration for {name} {version}")
        lines.extend(
            [
                "",
                f"{name} {version}",
                f"  License: {license_expression}",
                f"  Source: https://crates.io/api/v1/crates/{name}/{version}/download",
            ]
        )
        for label, content in notice_files(package, supplements):
            size += len(content.encode("utf-8"))
            if size > TOTAL_LIMIT:
                raise ValueError("combined license texts exceed the size limit")
            number = texts.setdefault(content, len(texts) + 1)
            lines.append(f"  [{number}] {label}")

    lines.extend(["", "License and notice texts"])
    for content, number in texts.items():
        lines.extend(["", f"[{number}]", content])
    with destination.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write("\n".join(lines) + "\n")
