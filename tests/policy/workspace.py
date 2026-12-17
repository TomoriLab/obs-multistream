"""Validate package identity and keep every test entry point in the top-level tests tree."""

import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
TESTS = ROOT / "tests"


def layers(folder):
    src = folder / "src"
    for child in src.iterdir():
        if child.is_file() and child.name not in {"main.rs", "lib.rs"}:
            yield f"Assign a domain or role to {child.relative_to(ROOT)}"
    for child in src.rglob("*"):
        if child.is_dir() and child.name in {"adapters", "infrastructure"}:
            yield f"Name the external role inside {folder.name}"
    for name in ("domain", "application"):
        forbidden = ["obs", "ipc", "storage", "keychain", "presentation", "network", "tls", "runtime"]
        if name == "domain":
            forbidden += ["application"]
        pattern = (
            r"\b(?:super|crate)::(?:"
            + "|".join(forbidden)
            + r")\b|\b(?:gpui|gpui_platform|libobs|std::fs|std::process)::"
        )
        for file in (src / name).rglob("*.rs"):
            if re.search(pattern, file.read_text(encoding="utf-8")):
                yield f"External dependency inside {file.relative_to(folder)}"


def problems():
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"],
            cwd=ROOT,
        )
    )
    for package in metadata["packages"]:
        name = package["name"]
        folder = Path(package["manifest_path"]).parent
        if not re.fullmatch(r"obs-multistream-[a-z0-9]+(?:-[a-z0-9]+)*", name) or folder.name != name:
            yield f"Invalid package directory or name: {name}"
        if (
            package["license"] != "Apache-2.0"
            or package["rust_version"] != "1.100.1"
            or package["edition"] != "2024"
        ):
            yield f"Unexpected license, edition or rust-version: {name}"
        yield from layers(folder)
        for target in package["targets"]:
            if "test" in target["kind"] and not Path(target["src_path"]).resolve().is_relative_to(
                TESTS
            ):
                yield f"Test outside tests/: {target['src_path']}"
        for source in folder.rglob("*.rs"):
            relative = source.relative_to(ROOT)
            if source.name == "tests.rs" or "tests" in relative.parts:
                yield f"Move test file to tests/: {relative}"
            elif re.search(
                r"#\s*\[\s*(?:[\w:]+::)?test\b|\bmod\s+tests\s*\{", source.read_text(encoding="utf-8")
            ):
                yield f"Move inline tests to tests/: {relative}"


if __name__ == "__main__":
    errors = list(problems())
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(bool(errors))
