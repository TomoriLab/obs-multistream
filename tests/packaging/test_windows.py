"""Exercise the Inno Setup build without installing software on the host."""

from pathlib import Path
import os
import platform
import struct
import subprocess
import tempfile
import sys
import unittest
from unittest.mock import patch

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from scripts.packaging import windows
from scripts.packaging.templates import render, values
from scripts.packaging.templates import ROOT


def pe_header(machine: int, dll: bool) -> bytes:
    # The build checks the COFF header; CI also loads the real compiled DLL.
    header = bytearray(512)
    header[:2] = b"MZ"
    struct.pack_into("<I", header, 60, 128)
    struct.pack_into("<4sH14xHHH", header, 128, b"PE\0\0", machine, 240, 0x2002 if dll else 2, 0x20B)
    return bytes(header)


class WindowsInstallerTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory())) / "build & stage"
        self.bundle = root / "obs-multistream"
        self.bundle.mkdir(parents=True)
        arm = platform.machine().lower() in ("arm64", "aarch64")
        self.machine = 0xAA64 if arm else 0x8664
        self.dll = self.bundle / "obs-multistream.dll"
        self.helper = self.bundle / "obs-multistream-settings.exe"
        self.dll.write_bytes(pe_header(self.machine, True))
        self.helper.write_bytes(pe_header(self.machine, False))
        self.dest = root / "installer.exe"
        self.compiler = root / "Inno Setup 6" / "ISCC.exe"
        self.compiler.parent.mkdir()
        self.compiler.touch()
        self.enterContext(patch.dict(os.environ, {"ProgramFiles(x86)": ""}))
        self.which = self.enterContext(patch("shutil.which", return_value=str(self.compiler)))
        self.run = self.enterContext(patch("subprocess.run"))

    def test_compile_from_staged_tree_with_spaces(self):
        def inspect_manifest(command, **kwargs):
            script = Path(command[-1])
            self.assertEqual(script.name, "obs-multistream.iss")
            self.assertNotEqual(script.parent, ROOT / "packaging/windows")
            contents = script.read_text("utf-8-sig")
            self.assertIn("AppVersion=1.2.3", contents)
            self.assertIn("VersionInfoVersion=1.2.3", contents)
            self.assertIn("dev.tomorilab.obs-multistream", contents)
            self.assertIn("AppName=OBS Multistream", contents)
            self.assertNotRegex(contents, r"@[A-Z_]+@")
            self.dest.write_bytes(b"MZ...")

        self.run.side_effect = inspect_manifest
        windows.build_installer(self.bundle, self.dest, "1.2.3")
        command = self.run.call_args.args[0]
        self.assertEqual(Path(command[0]), self.compiler)
        self.assertIn(f"/DBundlePath={self.bundle}", command)
        self.assertIn(f"/O{self.dest.parent}", command)
        self.assertIn(f"/F{self.dest.stem}", command)
        self.assertFalse(Path(command[-1]).exists())
        self.assertTrue((ROOT / "packaging/windows/obs-multistream.iss.in").is_file())
        self.assertTrue(self.run.call_args.kwargs["check"])
        self.assertFalse(self.run.call_args.kwargs.get("shell"))

    def test_native_os_only_and_separate_registration(self):
        for arch, flag, windows_arch in (("x86_64", "x64os", "x64"), ("aarch64", "arm64", "arm64")):
            with self.subTest(arch=arch):
                script = render(windows.TEMPLATE, values("1.2.3", arch))
                self.assertIn(f"ArchitecturesAllowed={flag}\n", script)
                self.assertIn(f"ArchitecturesInstallIn64BitMode={flag}\n", script)
                self.assertIn(f'dev.tomorilab.obs-multistream.{windows_arch}"', script)

    def test_reject_mixed_architectures_invalid_headers_and_swapped_pe_files(self):
        other = 0xAA64 if self.machine == 0x8664 else 0x8664
        for path, dll in [(self.dll, True), (self.helper, False)]:
            for bad in (b"MZ", pe_header(other, dll), pe_header(self.machine, not dll)):
                path.write_bytes(bad)
                with self.subTest(path=path), self.assertRaisesRegex(ValueError, "PE"):
                    windows.build_installer(self.bundle, self.dest, "1.2.3")
                path.write_bytes(pe_header(self.machine, dll))
        self.run.assert_not_called()

    def test_default_inno_setup_directory_and_missing_compiler(self):
        self.which.return_value = None
        with patch.dict(os.environ, {"ProgramFiles(x86)": str(self.compiler.parent.parent)}):
            self.run.side_effect = lambda *args, **kwargs: self.dest.write_bytes(b"MZ...")
            windows.build_installer(self.bundle, self.dest, "0.1.0")
            self.assertEqual(Path(self.run.call_args.args[0][0]), self.compiler)
            self.dest.unlink()
            self.compiler.unlink()
            with self.assertRaisesRegex(FileNotFoundError, "ISCC"):
                windows.build_installer(self.bundle, self.dest, "0.1.0")
            self.run.assert_called_once()

    def test_reject_invalid_versions_and_existing_files_before_invocation(self):
        for version in ["v1.2.3", "1.2", "1.2.3\n[Run]", "65536.0.0"]:
            with self.subTest(version=version), self.assertRaises(ValueError):
                windows.build_installer(self.bundle, self.dest, version)
        self.dest.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            windows.build_installer(self.bundle, self.dest, "0.1.0")
        self.assertEqual(self.dest.read_bytes(), b"keep")
        self.run.assert_not_called()

    def test_compiler_failure_and_missing_or_invalid_output(self):
        self.run.side_effect = subprocess.CalledProcessError(2, "ISCC.exe")
        with self.assertRaisesRegex(OSError, "ISCC"):
            windows.build_installer(self.bundle, self.dest, "0.1.0")
        self.run.side_effect = None
        with self.assertRaises(FileNotFoundError):
            windows.build_installer(self.bundle, self.dest, "0.1.0")
        self.run.side_effect = lambda *args, **kwargs: self.dest.write_bytes(b"error")
        with self.assertRaises(ValueError):
            windows.build_installer(self.bundle, self.dest, "0.1.0")


if __name__ == "__main__":
    unittest.main()
