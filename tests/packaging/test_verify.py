"""Reject unsafe or incomplete distribution archives before loading any binary."""

import hashlib
from pathlib import Path
import stat
import tempfile
import unittest
import zipfile

from verify import extract_portable, verify_checksums


class DeliveryValidation(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.archive = self.root / "plugin.zip"
        self.output = self.root / "check"
        self.executable = "obs-multistream.plugin/Contents/MacOS/obs-multistream"

    def write_member(self, name, mode):
        with zipfile.ZipFile(self.archive, "w") as archive:
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = mode << 16
            archive.writestr(entry, b"binary")

    def test_preserves_mode_and_rejects_flattened_mac_helpers(self):
        self.write_member(self.executable, stat.S_IFREG | 0o755)
        extract_portable(self.archive, self.output, {self.executable: 0o755})
        self.assertEqual((self.output / self.executable).read_bytes(), b"binary")
        self.write_member(self.executable, stat.S_IFREG | 0o644)
        with self.assertRaises(ValueError):
            extract_portable(self.archive, self.root / "bad", {self.executable: 0o755})

    def test_rejects_path_substitution_links_and_unexpected_members(self):
        for name, kind in (
            ("../escape", stat.S_IFREG),
            ("C:/escape", stat.S_IFREG),
            (self.executable, stat.S_IFLNK),
            ("private.key", stat.S_IFREG),
        ):
            self.write_member(name, kind | 0o755)
            with self.subTest(name=name), self.assertRaises(ValueError):
                extract_portable(self.archive, self.output, {self.executable: 0o755})
            self.assertFalse((self.root / "escape").exists())

    def test_manifest_must_match_expected_names_and_bytes(self):
        self.archive.write_bytes(b"payload")
        digest = hashlib.sha256(b"payload").hexdigest()
        sums = self.root / "SHA256SUMS"
        sums.write_text(f"{digest}  plugin.zip\n")
        verify_checksums(self.root, {"plugin.zip"})
        self.archive.write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            verify_checksums(self.root, {"plugin.zip"})
        self.archive.write_bytes(b"payload")
        for content in ("", f"{digest}  ../plugin.zip\n", f"{digest}  plugin.zip\n" * 2):
            sums.write_text(content)
            with self.assertRaises(ValueError):
                verify_checksums(self.root, {"plugin.zip"})
