"""Cross-platform unit tests for macOS deployment packages."""

from pathlib import Path
import plistlib
import struct
import tempfile
import unittest
from unittest.mock import patch
import xml.etree.ElementTree as ET

from scripts.packaging import macos as package_macos

COMPONENT_ID = "dev.tomorilab.obs-multistream"
BUNDLE_PATH = "Library/Application Support/obs-studio/plugins/obs-multistream.plugin"

MH_MAGIC = 0xFEEDFACE
MH_MAGIC_64 = 0xFEEDFACF
FAT_MAGIC = 0xCAFEBABE

CPU_TYPE_X86 = 0x00000007
CPU_TYPE_X86_64 = 0x01000007
CPU_TYPE_ARM64 = 0x0100000C

MH_EXECUTE = 2
MH_DYLIB = 6
MH_BUNDLE = 8


def macho_header(
    cputype: int,
    filetype: int,
    *,
    magic: int = MH_MAGIC_64,
    endian: str = "<",
    cpusubtype: int = 0,
) -> bytes:
    return struct.pack(f"{endian}8I", magic, cputype, cpusubtype, filetype, 0, 0, 0, 0)


class DistributionXmlTests(unittest.TestCase):
    def test_no_private_sdk_or_package_manager_paths_in_the_loader(self):
        dependencies = (
            "module:\n\t@rpath/libobs.framework/Versions/A/libobs (compatibility version 1.0.0)\n"
        )
        search = "cmd LC_RPATH\ncmdsize 48\npath @executable_path/../Frameworks (offset 12)\n"
        package_macos.check_paths(dependencies, search)
        for path in (
            "/opt/homebrew/lib/libobs.dylib",
            "/tmp/SDK/Qt6Core",
            "/Users/runner/build/lib.so",
        ):
            with self.subTest(path=path):
                with self.assertRaises(ValueError):
                    package_macos.check_paths(
                        dependencies.replace("@rpath/libobs.framework/Versions/A/libobs", path), search
                    )
                with self.assertRaises(ValueError):
                    package_macos.check_paths(
                        dependencies, search.replace("@executable_path/../Frameworks", path)
                    )

    def test_valid_per_user_arm64_distribution(self) -> None:
        raw = package_macos.distribution("1.2.3")
        self.assertIsInstance(raw, bytes)
        self.assertNotIn(b"x86_64", raw)

        root = ET.fromstring(raw)
        self.assertEqual(root.tag, "installer-gui-script")

        domains = root.find("domains")
        self.assertIsNotNone(domains)
        self.assertEqual(domains.attrib.get("enable_localSystem"), "false")
        self.assertEqual(domains.attrib.get("enable_anywhere"), "false")
        self.assertEqual(domains.attrib.get("enable_currentUserHome"), "true")

        options = root.find("options")
        self.assertIsNotNone(options)
        archs = [a.strip() for a in options.attrib.get("hostArchitectures", "").split(",") if a.strip()]
        self.assertEqual(archs, ["arm64"])

        os_versions = root.findall(".//allowed-os-versions/os-version")
        self.assertEqual(len(os_versions), 1)
        self.assertEqual(os_versions[0].attrib.get("min"), "13.0")
        self.assertNotIn("max", os_versions[0].attrib)

        pkg_refs = root.findall(".//pkg-ref")
        self.assertTrue(pkg_refs)
        self.assertTrue(all(ref.attrib.get("id") == COMPONENT_ID for ref in pkg_refs))
        versioned = [ref for ref in pkg_refs if "version" in ref.attrib]
        self.assertTrue(versioned)
        self.assertTrue(all(ref.attrib["version"] == "1.2.3" for ref in versioned))

    def test_rejects_malformed_versions(self) -> None:
        bad_versions = (
            "",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-rc.1",
            "1.2.3+build",
            " 1.2.3",
            "1.2.3\n",
            '1.2.3"/><injected/>',
            "١.٢.٣",
        )
        for version in bad_versions:
            with self.subTest(version=version):
                with self.assertRaises(ValueError):
                    package_macos.distribution(version)


class ComponentPlistTests(unittest.TestCase):
    def test_prohibits_relocation_with_expected_bundle_path(self) -> None:
        raw = package_macos.component_plist()
        self.assertIsInstance(raw, bytes)

        entries = plistlib.loads(raw)
        self.assertIsInstance(entries, list)
        self.assertEqual(len(entries), 1)
        component = entries[0]
        self.assertIs(component.get("BundleIsRelocatable"), False)
        self.assertEqual(component.get("RootRelativeBundlePath"), BUNDLE_PATH)


class CheckMachoTests(unittest.TestCase):
    def setUp(self) -> None:
        tempdir = tempfile.TemporaryDirectory()
        self.addCleanup(tempdir.cleanup)
        self.tmp = Path(tempdir.name)

    def _write(self, name: str, payload: bytes) -> Path:
        path = self.tmp / name
        path.write_bytes(payload)
        return path

    def test_accepts_arm64_plugin_and_helper(self) -> None:
        plugin = self._write("obs-multistream", macho_header(CPU_TYPE_ARM64, MH_BUNDLE))
        helper = self._write("obs-multistream-settings", macho_header(CPU_TYPE_ARM64, MH_EXECUTE))

        package_macos.check_macho(plugin, MH_BUNDLE)
        package_macos.check_macho(helper, MH_EXECUTE)

    def test_linker_requires_one_resolved_static_library_from_cargo(self):
        with patch.object(package_macos.subprocess, "run") as run:
            run.return_value.stdout = '{"reason":"build-finished","success":true}\n'
            run.return_value.returncode = 0
            with self.assertRaisesRegex(ValueError, "static library"):
                package_macos.link_bundle(self.tmp / "plugin", self.tmp)
            args = run.call_args.args[0]
            self.assertEqual(args[args.index("--crate-type") + 1], "staticlib")
            self.assertIn("--locked", args)

    def test_rejects_mismatched_filetype(self) -> None:
        cases = (
            ("plugin_as_exec", MH_BUNDLE, MH_EXECUTE),
            ("exec_as_plugin", MH_EXECUTE, MH_BUNDLE),
            ("dylib_as_plugin", MH_DYLIB, MH_BUNDLE),
        )
        for name, actual, expected in cases:
            with self.subTest(name=name):
                path = self._write(name, macho_header(CPU_TYPE_ARM64, actual))
                with self.assertRaises(ValueError):
                    package_macos.check_macho(path, expected)

    def test_rejects_fake_elf(self) -> None:
        elf = self._write("fake.so", b"\x7fELF" + b"\x00" * 60)
        for filetype in (MH_BUNDLE, MH_EXECUTE):
            with self.subTest(filetype=filetype):
                with self.assertRaises(ValueError):
                    package_macos.check_macho(elf, filetype)

    def test_rejects_truncated_headers(self) -> None:
        full = macho_header(CPU_TYPE_ARM64, MH_BUNDLE)
        for size in (0, 3, 4, 16, 28, 31):
            with self.subTest(size=size):
                path = self._write(f"trunc_{size}", full[:size])
                with self.assertRaises(ValueError):
                    package_macos.check_macho(path, MH_BUNDLE)

    def test_rejects_intel_and_non_arm64_macho(self) -> None:
        cases = (
            ("x86_64_plugin", macho_header(CPU_TYPE_X86_64, MH_BUNDLE), MH_BUNDLE),
            ("x86_64_helper", macho_header(CPU_TYPE_X86_64, MH_EXECUTE), MH_EXECUTE),
            ("i386_plugin", macho_header(CPU_TYPE_X86, MH_BUNDLE), MH_BUNDLE),
            ("big_endian_arm64", macho_header(CPU_TYPE_ARM64, MH_BUNDLE, endian=">"), MH_BUNDLE),
            ("macho32_arm64", macho_header(CPU_TYPE_ARM64, MH_BUNDLE, magic=MH_MAGIC), MH_BUNDLE),
            (
                "fat_universal",
                macho_header(CPU_TYPE_ARM64, MH_BUNDLE, magic=FAT_MAGIC, endian=">"),
                MH_BUNDLE,
            ),
        )
        for name, payload, filetype in cases:
            with self.subTest(name=name):
                path = self._write(name, payload)
                with self.assertRaises(ValueError):
                    package_macos.check_macho(path, filetype)


if __name__ == "__main__":
    unittest.main()
