"""Link an Apple Silicon OBS loadable bundle and build a per-user macOS installer."""

import json
import os
from pathlib import Path
import re
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile

from .templates import (
    PROJECT,
    PLUGIN,
    ROOT,
    TEMPLATES,
    load_spec,
    manifest,
    render_xml,
    safe_path,
    values,
    workspace_version,
)

MACOS = TEMPLATES / "macos"
LAYOUT = manifest(workspace_version())["platform"]["macos"]
SPEC = load_spec(MACOS / "package.toml", values(workspace_version()))
MH_BUNDLE = 8
MH_EXECUTE = 2


def distribution(version: str) -> bytes:
    """Only the installing user's home is a valid domain for the OBS 33 bundle."""
    return render_xml(
        MACOS / "Distribution.xml.in",
        {
            **values(version),
            "COMPONENT": SPEC["component"],
        },
    )


def component_plist() -> bytes:
    return render_xml(
        MACOS / "components.plist.in",
        {
            **values(workspace_version()),
            "BUNDLE": LAYOUT["bundle"],
            "PLUGINS": SPEC["plugins"],
        },
    )


def check_macho(path: Path, filetype: int) -> None:
    with path.open("rb") as binary:
        header = binary.read(32)
    if len(header) == 32:
        magic, cpu, _, kind = struct.unpack_from("<4I", header)
        if (magic, cpu, kind) == (0xFEEDFACF, 0x0100000C, filetype):
            return
    raise ValueError(f"expected a single arm64 Mach-O of type {filetype}: {path.name}")


def link_inputs(messages: list[dict]) -> tuple[Path, Path, list[str]]:
    # Cargo assigns a separate build-script directory to each feature/profile combination.
    # Using the exact build event avoids mixing a release archive with a stale debug bridge.
    archives = [
        record
        for record in messages
        if record["reason"] == "compiler-artifact"
        and record["target"]["name"] == (PLUGIN + "-plugin").replace("-", "_")
        and record["target"]["kind"] == ["staticlib"]
    ]
    if len(archives) != 1:
        raise ValueError("expected one OBS static library from Cargo")
    archive = archives[0]
    package = [m for m in messages if m.get("package_id") == archive["package_id"]]
    outputs = [m["out_dir"] for m in package if m["reason"] == "build-script-executed"]
    prefix = "native-static-libs: "
    flags = [
        m["message"]["message"].removeprefix(prefix)
        for m in package
        if m["reason"] == "compiler-message" and m["message"]["message"].startswith(prefix)
    ]
    libraries = [Path(p) for p in archive["filenames"] if p.endswith(".a")]
    if len(libraries) != 1 or len(outputs) != 1 or len(flags) != 1 or not flags[0]:
        raise ValueError("incomplete Cargo link inputs for the macOS bundle")
    return libraries[0], Path(outputs[0]) / "bridge/link-Release.txt", shlex.split(flags[0])


def link_bundle(binary: Path, target: Path) -> None:
    # A Rust cdylib is MH_DYLIB. The macOS deployment artifact must be a real MH_BUNDLE.
    result = subprocess.run(
        [
            "cargo",
            "rustc",
            "--locked",
            "--release",
            "--lib",
            "--features",
            "native",
            "-p",
            manifest(workspace_version())["delivery"]["cargo_packages"][0],
            "--target-dir",
            target,
            "--message-format=json",
            "--crate-type",
            "staticlib",
            "--",
            "--print=native-static-libs",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        text=True,
        encoding="utf-8",
    )
    records = [json.loads(line) for line in result.stdout.splitlines()]
    if result.returncode:
        for item in records:
            if item["reason"] == "compiler-message":
                print(item["message"].get("rendered", ""), file=sys.stderr)
        result.check_returncode()
    archive, link_file, flags = link_inputs(records)
    bridge = [Path(line) for line in link_file.read_text("utf-8").splitlines() if line]
    if not bridge or not all(p.is_absolute() and p.is_file() for p in [archive, *bridge]):
        raise ValueError("missing bridge, OBS or Qt library")
    with tempfile.TemporaryDirectory(dir=binary.parent) as folder:
        exports = Path(folder) / "exports.txt"
        symbols = SPEC["exports"]
        exports.write_text("\n".join(symbols) + "\n", encoding="ascii")
        output = Path(folder) / PLUGIN
        subprocess.run(
            [
                "/usr/bin/xcrun",
                "clang++",
                "-arch",
                SPEC["architecture"],
                "-bundle",
                f"-mmacosx-version-min={PROJECT['MIN_MACOS']}",
                "-Wl,-dead_strip",
                f"-Wl,-rpath,{SPEC['frameworks']}",
                "-Xlinker",
                "-exported_symbols_list",
                "-Xlinker",
                exports,
                *(f"-Wl,-u,{symbol}" for symbol in symbols),
                archive,
                *bridge,
                *flags,
                "-o",
                output,
            ],
            check=True,
        )
        check_macho(output, MH_BUNDLE)
        os.replace(output, binary)


def check_paths(libraries: str, load_commands: str) -> None:
    # DYLD search variables can hide a dependence on files that exist only on the build runner.
    dependencies = [
        line.strip().split(" (compatibility version")[0]
        for line in libraries.splitlines()[1:]
        if line.strip()
    ]
    search = re.findall(r"cmd LC_RPATH\s+cmdsize \d+\s+path (.*?) \(offset \d+\)", load_commands)
    if not dependencies or len(search) != load_commands.count("cmd LC_RPATH"):
        raise ValueError("incomplete Mach-O loader information")
    for path in dependencies + search:
        if not path.startswith(
            ("/System/Library/", "/usr/lib/", "@rpath/", "@executable_path/", "@loader_path/")
        ):
            raise ValueError(f"non-portable Mach-O path: {path}")


def prepare_bundle(bundle: Path, target: Path) -> None:
    folder = bundle / LAYOUT["bin"]
    helper = folder / LAYOUT["helper"]
    check_macho(helper, MH_EXECUTE)
    link_bundle(folder / PLUGIN, target)
    # Apple Silicon requires valid code signatures. These local signatures carry no
    # Developer ID and do not represent Apple notarization or installer signing.
    for item in (helper, bundle):
        executable = item if item == helper else folder / PLUGIN
        check_paths(
            subprocess.check_output(["/usr/bin/otool", "-L", executable], text=True),
            subprocess.check_output(["/usr/bin/otool", "-l", executable], text=True),
        )
        subprocess.run(
            ["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", item],
            check=True,
        )
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", bundle], check=True)


def build_pkg(bundle: Path, dest: Path, version: str) -> None:
    xml = distribution(version)
    if os.path.lexists(dest):
        raise FileExistsError(dest)
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        work = Path(temp)
        root = work / "payload"
        shutil.copytree(bundle, root / safe_path(SPEC["plugins"]) / LAYOUT["bundle"])
        (work / "components.plist").write_bytes(component_plist())
        (work / "Distribution").write_bytes(xml)
        subprocess.run(
            [
                "/usr/bin/pkgbuild",
                "--root",
                root,
                "--identifier",
                PROJECT["BUNDLE_ID"],
                "--version",
                version,
                "--install-location",
                "/",
                "--component-plist",
                work / "components.plist",
                work / safe_path(SPEC["component"]),
            ],
            check=True,
        )
        subprocess.run(
            [
                "/usr/bin/productbuild",
                "--distribution",
                work / "Distribution",
                "--package-path",
                work,
                dest,
            ],
            check=True,
        )
