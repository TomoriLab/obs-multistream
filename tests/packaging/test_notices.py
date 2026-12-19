"""Exercise release notice generation without a registry or network access."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from scripts.packaging import notices as package_notices


LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc"
MACOS = "aarch64-apple-darwin"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


class NoticeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.output = self.root / "THIRD_PARTY_LICENSES.txt"
        self.metadata = {"packages": [], "workspace_members": []}
        self.tree = []
        for name in ("obs-multistream-plugin", "obs-multistream-settings"):
            crate = self.crate(name)
            crate["source"] = None
            self.metadata["workspace_members"].append(crate["id"])
            self.tree[-1] += f" ({self.root}/workspace with spaces/{name})"
            self.write(crate, "LICENSE", "workspace only")
        self.cargo = self.enterContext(
            patch.object(package_notices.subprocess, "run", side_effect=self.run_cargo)
        )

    def crate(self, name, version="1.0.0", license="MIT"):
        crate = {
            "name": name,
            "version": version,
            "id": f"{name}@{version}",
            "source": REGISTRY,
            "manifest_path": str(self.root / f"{name}-{version}" / "Cargo.toml"),
            "license": license,
            "license_file": None,
        }
        self.metadata["packages"].append(crate)
        self.tree.append(f"{name} v{version}")
        return crate

    def write(self, crate, filename, contents):
        path = Path(crate["manifest_path"]).parent / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents.encode("utf-8"))
        return path

    def run_cargo(self, args, **kwargs):
        self.assertEqual(args[0], "cargo")
        if args[1] == "metadata":
            output = json.dumps(self.metadata)
        else:
            self.assertEqual(args[1], "tree")
            output = "\r\n".join(self.tree) + "\r\n"
        return subprocess.CompletedProcess(args, 0, stdout=output, stderr="")

    def generate(self, target=LINUX):
        package_notices.write_notices(self.output, target)
        return self.output.read_bytes()

    def test_target_and_native_packages_select_the_runtime_graph_offline(self):
        runtime = self.crate("runtime", "0.1.2+build.3", "MIT/Apache-2.0")
        self.write(runtime, "license-mit", "Permission granted\r\n")
        self.write(runtime, "NOTICE", "Contributor names")
        self.tree += [self.tree[-1] + " (*)", ""]
        self.write(self.crate("build-only"), "LICENSE", "build only")
        self.tree.pop()
        for target in (LINUX, WINDOWS, MACOS, "aarch64-unknown-linux-gnu", "aarch64-pc-windows-msvc"):
            with self.subTest(target=target):
                result = self.generate(target).decode("utf-8")
                self.output.unlink()
                self.assertIn(target, result)
                self.assertIn("MIT OR Apache-2.0", result)
                self.assertIn("https://crates.io/api/v1/crates/runtime/0.1.2+build.3/download", result)
                self.assertIn("Contributor names", result)
                self.assertEqual(result.count("Permission granted"), 1)
                self.assertNotIn("build only", result)
                self.assertNotIn("workspace only", result)
                self.assertNotIn(str(self.root), result)
                self.assertNotIn("\r", result)
                calls = {call.args[0][1]: call.args[0] for call in self.cargo.call_args_list}
                for action, selector in (("metadata", "--filter-platform"), ("tree", "--target")):
                    args = calls[action]
                    self.assertIn("--locked", args)
                    self.assertIn("--offline", args)
                    self.assertEqual(args[args.index(selector) + 1], target)
                    self.assertEqual(args[args.index("--features") + 1], "native")
                tree = calls["tree"]
                self.assertIn("obs-multistream-plugin", tree)
                self.assertIn("obs-multistream-settings", tree)
                self.assertEqual(tree[tree.index("--edges") + 1], "normal,no-proc-macro")

    def test_nested_texts_declared_file_and_repeated_versions_are_stable(self):
        first = self.crate("example", license=None)
        first["license_file"] = "terms/legal.txt"
        self.write(first, "terms/legal.txt", "First edition")
        second = self.crate("example", "2.0.0")
        for path, content in (
            ("LICENSE", "Second edition"),
            ("vendor/COPYING.LIB", "Library license"),
            ("vendor/LICENSES/BSD-3-Clause.txt", "Library terms"),
            ("src/spin/LICENSE", "Embedded component"),
            ("CONTRIBUTORS.md", "Acknowledgements"),
            ("THIRD_PARTY", "Additional terms"),
            ("vendor/NOTICE.txt", "Upstream notice"),
            ("src/copying.rs", "Unrelated code"),
            ("tests/fonts/LICENSE", "Fixture attribution"),
        ):
            self.write(second, path, content)
        result = self.generate()
        self.tree.reverse()
        self.metadata["packages"].reverse()
        self.output.unlink()
        self.assertEqual(self.generate(), result)
        for word in (
            b"First edition",
            b"Second edition",
            b"Library license",
            b"Library terms",
            b"Embedded component",
            b"Additional terms",
            b"Upstream notice",
            b"Acknowledgements",
        ):
            self.assertIn(word, result)
        self.assertNotIn(b"Unrelated code", result)
        self.assertNotIn(b"Fixture attribution", result)

    def test_supplements_are_version_specific_and_attributed(self):
        self.write(self.crate("taffy", "0.16.1"), "README.md", "Unrelated file")
        result = self.generate()
        self.assertIn(b"https://github.com/DioxusLabs/taffy/blob/d0ab9cf7", result)
        self.assertIn(b"Visly Inc.", result)
        self.assertNotIn(b"Unrelated file", result)
        self.output.unlink()
        self.write(self.crate("taffy", "0.17.0"), "NOTICE", "No license text")
        with self.assertRaisesRegex(ValueError, "taffy.*0.17.0"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_rejects_foreign_path_crates_and_incomplete_metadata(self):
        crate = self.crate("foreign")
        self.write(crate, "LICENSE", "Private checkout")
        for source in (None, "git+https://example.invalid/foreign"):
            crate["source"] = source
            with self.assertRaisesRegex(ValueError, "foreign"):
                self.generate()
        self.metadata["packages"].pop()
        with self.assertRaisesRegex(ValueError, "foreign"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_rejects_escaped_declared_license_and_oversize_input(self):
        crate = self.crate("outside")
        self.write(crate, "LICENSE", "Permissible")
        secret = self.root / "private"
        secret.write_bytes(b"Private data")
        for path in ("../private", str(secret)):
            crate["license_file"] = path
            with self.assertRaises(ValueError):
                self.generate()
        crate["license_file"] = None
        self.write(crate, "LICENSE", "a" * 1024 * 1024)
        with self.assertRaises(ValueError):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_rejects_symlink_to_another_directory(self):
        crate = self.crate("linked")
        original = self.write(crate, "README.md", "Not a license")
        secret = self.root / "private"
        secret.write_bytes(b"Private data")
        try:
            original.with_name("LICENSE").symlink_to(secret)
        except OSError as error:
            self.skipTest(str(error))
        with self.assertRaises(ValueError):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_rejects_symlinked_package_root(self):
        crate = self.crate("linked-package")
        root = Path(crate["manifest_path"]).parent
        private = self.root / "private"
        private.mkdir()
        (private / "LICENSE").write_bytes(b"Not a package")
        try:
            root.symlink_to(private, target_is_directory=True)
        except OSError as error:
            self.skipTest(str(error))
        with self.assertRaises(ValueError):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_cargo_error_is_reported_before_creating_destination(self):
        self.cargo.side_effect = None
        self.cargo.return_value = subprocess.CompletedProcess([], 101, "", "offline cache missing")
        with self.assertRaisesRegex(ValueError, "offline cache missing"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_combined_text_limit_and_unknown_target(self):
        self.write(self.crate("one"), "LICENSE", "First license")
        self.write(self.crate("two"), "LICENSE", "Second license")
        with self.assertRaises(ValueError):
            self.generate("all")
        self.cargo.assert_not_called()
        with patch.object(package_notices, "TOTAL_LIMIT", 20), self.assertRaises(ValueError):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_wayland_and_accesskit_embedded_attributions(self):
        wayland = self.crate("wayland-client", "0.31.15")
        self.write(wayland, "LICENSE", "Crate terms")
        self.write(
            wayland,
            "wayland.xml",
            "<protocol><copyright>Jane &amp; Co.</copyright><interface>Omit me</interface></protocol>",
        )
        self.write(self.crate("accesskit", "0.24.1"), "README", "Read me")
        result = self.generate()
        self.assertIn(b"Jane & Co.", result)
        self.assertNotIn(b"Omit me", result)
        self.assertIn(b"The Chromium Authors", result)
        self.assertIn(b"The AccessKit Authors", result)

    def test_rejects_linked_license_content(self):
        crate = self.crate("linked-file")
        private = self.root / "private"
        private.write_bytes(b"Not a package")
        folder = Path(crate["manifest_path"]).parent
        folder.mkdir()
        try:
            (folder / "LICENSE").hardlink_to(private)
        except OSError as error:
            self.skipTest(str(error))
        with self.assertRaises(ValueError):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_existing_destination_is_preserved(self):
        self.write(self.crate("example"), "LICENSE", "Example terms")
        self.output.write_bytes(b"Existing contents")
        with self.assertRaises(FileExistsError):
            self.generate()
        self.assertEqual(self.output.read_bytes(), b"Existing contents")
