"""Mirroring checks exercise the CLI against disposable source and translation trees."""

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "sync_i18n.py"


class Localization(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.source = self.root / "crates/obs-multistream-demo/src/obs/detail.rs"
        self.source.parent.mkdir(parents=True)
        self.source.write_text('let value = tr("demo.key");', encoding="utf-8")
        for language in ["ko", "en", "jp"]:
            path = self.root / "i18n" / language / "old.po"
            path.parent.mkdir(parents=True)
            tag = "ja" if language == "jp" else language
            path.write_text(
                'msgid ""\nmsgstr ""\n"Language: '
                + tag
                + '\\n"\n"Content-Type: text/plain; charset=UTF-8\\n"\n\n'
                '#. Translator comment\nmsgid "demo.key"\nmsgstr "' + tag + ' {id}"\n',
                encoding="utf-8",
            )

    def cli(self, *args):
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--root", str(self.root), *args],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_relocate_and_preserve(self):
        self.assertNotEqual(self.cli("--check").returncode, 0)
        result = self.cli("--sync")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.cli("--check").returncode, 0)
        path = self.root / "i18n/jp/crates/obs-multistream-demo/src/obs/detail.po"
        self.assertIn('msgstr "ja {id}"', path.read_text(encoding="utf-8"))
        self.assertIn("#. Translator comment", path.read_text(encoding="utf-8"))
        self.source.rename(self.source.with_name("renamed.rs"))
        self.assertNotEqual(self.cli("--check").returncode, 0)
        self.assertEqual(self.cli("--sync").returncode, 0)
        self.assertFalse(path.exists())
        self.assertTrue(path.with_name("renamed.po").exists())

    def test_duplicate_failure_preserves_existing_catalog(self):
        path = self.root / "i18n/ko/old.po"
        before = path.read_bytes()
        path.with_name("duplicate.po").write_bytes(before)
        self.assertNotEqual(self.cli("--sync").returncode, 0)
        self.assertEqual(path.read_bytes(), before)

    def test_missing_and_invalid_placeholders_fail(self):
        self.assertEqual(self.cli("--sync").returncode, 0)
        path = next((self.root / "i18n/ko").rglob("*.po"))
        path.write_text(path.read_text(encoding="utf-8").replace("{id}", "{other}"), encoding="utf-8")
        self.assertNotEqual(self.cli("--check").returncode, 0)
        path.unlink()
        self.assertNotEqual(self.cli("--check").returncode, 0)
