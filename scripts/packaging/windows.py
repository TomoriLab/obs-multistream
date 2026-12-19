"""Compile a validated OBS Multistream staging directory with Inno Setup."""

import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

from scripts.packaging.templates import TEMPLATES, manifest, render, values

TEMPLATE = TEMPLATES / "windows/obs-multistream.iss.in"


def find_compiler() -> Path:
    # GitHub's Windows image can have Inno Setup installed outside PATH.
    program_files = os.environ.get("ProgramFiles(x86)")
    if program_files:
        compiler = Path(program_files) / "Inno Setup 6" / "ISCC.exe"
        if compiler.is_file():
            return compiler
    if compiler_path := shutil.which("ISCC.exe"):
        return Path(compiler_path)
    raise FileNotFoundError("Inno Setup 6 (ISCC.exe) is required for the Windows installer")


def check_pe(path: Path, machine: int, *, dll: bool) -> None:
    """Check the COFF machine, executable type and PE32+ optional header."""
    with path.open("rb") as stream:
        dos = stream.read(64)
        if len(dos) != 64 or dos[:2] != b"MZ":
            raise ValueError(f"invalid PE file: {path}")
        stream.seek(int.from_bytes(dos[60:], "little"))
        header = stream.read(26)
    if len(header) != 26 or header[:4] != b"PE\0\0":
        raise ValueError(f"invalid PE signature: {path}")
    cpu, size, flags, magic = struct.unpack_from("<H14xHHH", header, 4)
    if cpu != machine or size < 2 or magic != 0x20B:
        raise ValueError(f"expected a PE32+ binary for machine {machine:#x}: {path}")
    if not flags & 0x0002 or bool(flags & 0x2000) != dll:
        raise ValueError(f"unexpected PE executable type: {path}")


def build_installer(bundle: Path, dest: Path, version: str) -> None:
    """Build one setup executable in the caller's private output directory."""
    context = values(version)
    if os.path.lexists(dest):
        raise FileExistsError(f"output path already exists: {dest}")
    layout = manifest(version)["platform"]["windows"]
    machine = int(context["PE_MACHINE"])
    check_pe(bundle / layout["module"], machine, dll=True)
    check_pe(bundle / layout["helper"], machine, dll=False)
    with tempfile.TemporaryDirectory(dir=dest.parent) as directory:
        script = Path(directory) / TEMPLATE.stem
        script.write_text(render(TEMPLATE, context), encoding="utf-8-sig")
        try:
            subprocess.run(
                [
                    str(find_compiler()),
                    f"/DBundlePath={bundle}",
                    f"/O{dest.parent}",
                    f"/F{dest.stem}",
                    str(script),
                ],
                check=True,
            )
        except subprocess.CalledProcessError as error:
            raise OSError(f"ISCC.exe failed with exit code {error.returncode}") from error
    with dest.open("rb") as setup:
        if setup.read(2) != b"MZ":
            raise ValueError(f"ISCC.exe produced an invalid Windows executable: {dest}")
