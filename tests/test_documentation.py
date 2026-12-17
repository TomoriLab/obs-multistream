"""Check English defaults, Korean editions and local links without a network connection."""

from pathlib import Path
import re
import unittest
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"


def links(path):
    text = path.read_text(encoding="utf-8")
    text = re.sub(r"^(```|~~~).*?^\1", "", text, flags=re.M | re.S)
    return re.findall(r"!?\[[^]\n]*\]\(([^)]+)\)", text)


def slugs(path):
    titles = re.findall(r"^#{1,6} (.+)$", path.read_text(encoding="utf-8"), flags=re.M)
    return {re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-") for title in titles}


class Manuals(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = sorted([*ROOT.glob("*.md"), *DOCS.rglob("*.md"), *(ROOT / "i18n").rglob("*.md")])
        cls.peers = {}
        for english in cls.files:
            if english.name.endswith(".ko.md"):
                continue
            if english.parent == ROOT:
                folder = DOCS / "ko"
            elif english.is_relative_to(DOCS / "en"):
                folder = DOCS / "ko" / english.parent.relative_to(DOCS / "en")
            else:
                folder = english.parent
            korean = folder / english.with_suffix(".ko.md").name
            if korean in cls.peers:
                raise ValueError(f"Two documents share the same Korean edition: {korean}")
            cls.peers[english] = korean
            cls.peers[korean] = english

    def test_complete_pairs_and_english_only_at_root(self):
        self.assertEqual(list(ROOT.glob("*.ko.md")), [])
        for path in DOCS.rglob("*.md"):
            language = "ko" if path.name.endswith(".ko.md") else "en"
            self.assertTrue(path.is_relative_to(DOCS / language), path.relative_to(ROOT))
        self.assertEqual(set(self.files), set(self.peers))

    def test_language_switches(self):
        for path in self.files:
            with self.subTest(path=path.relative_to(ROOT)):
                targets = {
                    (path.parent / link).resolve()
                    for link in links(path)
                    if link.endswith(".md") and not urlsplit(link).scheme
                }
                self.assertIn(self.peers.get(path), targets)
                text = path.read_text(encoding="utf-8")
                if path.name.endswith(".ko.md"):
                    self.assertRegex(text, r"[가-힣]")
                else:
                    self.assertNotRegex(text.replace("[한국어]", ""), r"[가-힣]")

    def test_local_links_resolve_in_the_selected_language(self):
        for path in self.files:
            korean = path.name.endswith(".ko.md")
            for link in links(path):
                parsed = urlsplit(link)
                if parsed.scheme or parsed.netloc:
                    continue
                with self.subTest(path=path.relative_to(ROOT), link=link):
                    target = (path.parent / unquote(parsed.path)).resolve() if parsed.path else path
                    self.assertTrue(target.is_relative_to(ROOT))
                    self.assertTrue(target.exists(), link)
                    if target.suffix == ".md":
                        if korean != target.name.endswith(".ko.md"):
                            self.assertEqual(target, self.peers.get(path))
                        if parsed.fragment:
                            self.assertIn(unquote(parsed.fragment), slugs(target))
