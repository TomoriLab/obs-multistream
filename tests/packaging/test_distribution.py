"""Verify portable package contents, metadata and failure handling on every runner."""

import hashlib
import os
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from scripts.packaging import distribute, stage as package
from scripts.packaging.templates import version_string


class DistributionTests(unittest.TestCase):
    def test_flags_cannot_label_a_cross_build_as_a_native_package(self):
        with patch.dict(os.environ, clear=True):
            host = distribute.SPEC["platform"]["linux"]["target"]
            with patch(
                "scripts.packaging.distribute.subprocess.check_output", return_value=f"host: {host}\n"
            ):
                distribute.check_toolchain(host)
                os.environ["CARGO_BUILD_TARGET"] = "other-target"
                with self.assertRaises(ValueError):
                    distribute.check_toolchain(host)
            os.environ.pop("CARGO_BUILD_TARGET")
            with patch(
                "scripts.packaging.distribute.subprocess.check_output",
                return_value="host: unexpected\n",
            ):
                with self.assertRaises(ValueError):
                    distribute.check_toolchain(host)

    def test_archive_refuses_an_unexpected_file_and_an_absent_helper(self):
        bundle, _ = self.stage("linux")
        missing = bundle / "obs-multistream-settings"
        missing.unlink()
        with self.assertRaises(ValueError):
            distribute.write_archive(bundle, self.root / "missing.tar.gz", "linux", 0)
        missing.write_bytes(b"settings")
        (bundle / "data" / "unintended.key").write_bytes(b"not part of the release")
        with self.assertRaises(ValueError):
            distribute.write_archive(bundle, self.root / "extra.tar.gz", "linux", 0)

    def test_release_timestamp_defaults_to_commit_time_and_validates_override(self):
        with patch.dict(os.environ, clear=True):
            with patch(
                "scripts.packaging.distribute.subprocess.check_output", return_value="1780000100\n"
            ):
                self.assertEqual(distribute.release_epoch("a" * 40), 1780000100)
            os.environ["SOURCE_DATE_EPOCH"] = "1700000000"
            self.assertEqual(distribute.release_epoch("b" * 40), 1700000000)
            os.environ["SOURCE_DATE_EPOCH"] = "-1"
            with self.assertRaises(ValueError):
                distribute.release_epoch("b" * 40)

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "build path"
        self.root.mkdir()

    def stage(self, system):
        source, module = package.ARTIFACTS[system]
        helper = "obs-multistream-settings" + (".exe" if system == "windows" else "")
        (self.root / source).write_bytes(b"module")
        (self.root / helper).write_bytes(b"native helper")
        folder = self.root / system
        package.stage(folder, system, self.root, 0)
        bundle = next(folder.iterdir())
        data = bundle / ("Contents/Resources" if system == "macos" else "data")
        for asset in ("SOURCE.txt", "THIRD_PARTY_LICENSES.txt", "GPL-3.0.txt"):
            (data / asset).write_text("fixture")
        if system == "macos":
            signature = bundle / "Contents/_CodeSignature/CodeResources"
            signature.parent.mkdir()
            signature.write_bytes(b"fixture")
        prefix = "Contents/MacOS/" if system == "macos" else ""
        return bundle, {prefix + module, prefix + helper}

    def test_each_archive_contains_exactly_one_plugin_root_and_preserves_the_executables(self):
        for system in ("linux", "macos", "windows"):
            with self.subTest(system=system):
                bundle, executables = self.stage(system)
                suffix = ".tar.gz" if system == "linux" else ".zip"
                expected = {
                    p.relative_to(bundle.parent).as_posix(): p.read_bytes()
                    for p in bundle.rglob("*")
                    if p.is_file()
                }
                a = self.root / (system + suffix)
                b = self.root / (system + "-again" + suffix)
                for out in (a, b):
                    distribute.write_archive(bundle, out, system, 1700000000)
                self.assertEqual(a.read_bytes(), b.read_bytes())
                if system == "linux":
                    with tarfile.open(a) as archive:
                        files = {
                            m.name: (m.mode, archive.extractfile(m).read())
                            for m in archive.getmembers()
                            if m.isfile()
                        }
                        self.assertTrue(all(m.uid == m.gid == 0 for m in archive))
                else:
                    with zipfile.ZipFile(a) as archive:
                        files = {
                            m.filename: (stat.S_IMODE(m.external_attr >> 16), archive.read(m))
                            for m in archive.infolist()
                            if not m.is_dir()
                        }
                        self.assertIsNone(archive.testzip())
                self.assertEqual(set(files), set(expected))
                for name, (mode, data) in files.items():
                    self.assertEqual(data, expected[name])
                    self.assertEqual(mode, 0o755 if name.split("/", 1)[1] in executables else 0o644)

    @unittest.skipUnless(os.name == "posix", "POSIX file type fixture")
    def test_archive_rejects_links_and_does_not_overwrite(self):
        bundle, _ = self.stage("linux")
        output = self.root / "trial.tar.gz"
        output.write_bytes(b"retain")
        with self.assertRaises(FileExistsError):
            distribute.write_archive(bundle, output, "linux", 0)
        self.assertEqual(output.read_bytes(), b"retain")
        output.unlink()
        (bundle / "leak").symlink_to(self.root / "libobs_multistream_plugin.so")
        with self.assertRaises(ValueError):
            distribute.write_archive(bundle, output, "linux", 0)
        self.assertFalse(output.exists())

    def test_installer_failure_does_not_publish_a_partial_set(self):
        output = self.root / "packages"
        with patch("scripts.packaging.distribute.prepare", side_effect=ValueError("fixture")):
            with self.assertRaisesRegex(ValueError, "fixture"):
                distribute.build(output, self.root, "linux", "a" * 40, 0)
        self.assertFalse(output.exists())
        output.mkdir()
        marker = output / "keep.txt"
        marker.write_text("existing")
        with self.assertRaises(FileExistsError):
            distribute.build(output, self.root, "linux", "a" * 40, 0)
        self.assertEqual(marker.read_text(), "existing")

    def test_manifests_are_sorted_and_cover_every_delivery_file(self):
        for name in ("z.zip", "a.pkg"):
            (self.root / name).write_bytes(name.encode())
        distribute.checksums(self.root)
        expected = [
            hashlib.sha256(name.encode()).hexdigest() + "  " + name for name in ("a.pkg", "z.zip")
        ]
        self.assertEqual((self.root / "SHA256SUMS").read_text().splitlines(), expected)

    def test_unexpected_architecture_and_release_name_are_rejected(self):
        for platform, arch in (("macos", "x86_64"), ("windows", "i686"), ("linux", "riscv64")):
            with self.subTest(platform=platform), self.assertRaises(ValueError):
                distribute.check_host(platform, arch)
        for broken in ("../0.1.0", "0001.0.0", "65536.0.0", "1.0.0\n", "nightly", None):
            with self.subTest(version=broken), self.assertRaises(ValueError):
                version_string(broken)
