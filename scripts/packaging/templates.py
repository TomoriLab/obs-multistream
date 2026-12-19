"""Read packaging metadata and render only explicit @FIELD@ substitutions."""

from pathlib import Path
import platform
import re
import tomllib
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parents[2]
TEMPLATES = ROOT / "packaging"
MANIFEST = TEMPLATES / "manifest.toml"
FIELDS = re.compile(r"@([A-Za-z_][A-Za-z0-9_]*)@")
CONFIG = tomllib.loads(MANIFEST.read_text("utf-8"))
PROJECT = CONFIG["project"]
PLUGIN = PROJECT["NAME"]


def version_string(value: str) -> str:
    if not isinstance(value, str) or not re.fullmatch(r"[0-9]{1,5}(?:\.[0-9]{1,5}){2}", value):
        raise ValueError("expected a major.minor.patch workspace version")
    if any(int(part) > 65535 or str(int(part)) != part for part in value.split(".")):
        raise ValueError("expected three canonical 16-bit version numbers")
    return value


def workspace_version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        return version_string(tomllib.load(manifest)["workspace"]["package"]["version"])


def machine_arch(machine: str | None = None) -> str:
    raw = platform.machine().lower() if machine is None else machine.lower()
    arch = {"arm64": "aarch64", "amd64": "x86_64"}.get(raw, raw)
    if arch not in CONFIG["architecture"]:
        raise ValueError(f"unsupported architecture: {raw}")
    return arch


def values(version: str, arch: str | None = None) -> dict[str, str]:
    return {**PROJECT, **CONFIG["architecture"][machine_arch(arch)], "VERSION": version_string(version)}


def substitute(text: str, context: dict[str, str]) -> str:
    def field(match):
        name = match[1]
        value = context.get(name)
        if not isinstance(value, str) or any(c in value for c in "\0\r\n") or FIELDS.search(value):
            raise ValueError(f"missing or invalid packaging field: {name}")
        return value

    return FIELDS.sub(field, text)


def render(path: Path, context: dict[str, str]) -> str:
    return substitute(path.read_text(encoding="utf-8"), context)


def render_xml(path: Path, context: dict[str, str]) -> bytes:
    encoded = {key: escape(value, {'"': "&quot;", "'": "&apos;"}) for key, value in context.items()}
    return render(path, encoded).encode("utf-8")


def load_spec(path: Path, context: dict[str, str]) -> dict:
    # Substitute string values after parsing. A value can never inject another TOML key.
    def resolve(item):
        if isinstance(item, dict):
            return {key: resolve(value) for key, value in item.items()}
        if isinstance(item, list):
            return [resolve(value) for value in item]
        if isinstance(item, str):
            return substitute(item, context)
        return item

    return resolve(tomllib.loads(path.read_text(encoding="utf-8")))


def safe_path(value: str) -> Path:
    if (
        any(part in ("", ".", "..") for part in value.split("/"))
        or any(c in value for c in "\\:")
        or any(ord(c) < 32 for c in value)
    ):
        raise ValueError(f"invalid relative package path: {value!r}")
    return Path(value)


def manifest(version: str, arch: str | None = None) -> dict:
    spec = load_spec(MANIFEST, values(version, arch))
    for key, value in spec["delivery"].items():
        if key in ("notices", "cargo_packages"):
            for notice in value:
                safe_path(notice)
        else:
            safe_path(value)
    for target in spec["platform"].values():
        for key, value in target.items():
            if key == "machines" or (key == "bin" and value == ""):
                continue
            for path in value if isinstance(value, list) else [value]:
                safe_path(path)
    return spec
