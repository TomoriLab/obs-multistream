"""Exercise the workspace rules and the CI entry points that cover native boundaries."""

from pathlib import Path
import tempfile
import unittest

from policy import workspace

ROOT = Path(__file__).resolve().parents[1]


class WorkspaceRules(unittest.TestCase):
    def test_layer_checker_recognizes_role_dependencies_and_nested_generic_folders(self):
        with tempfile.TemporaryDirectory() as temporary:
            package = Path(temporary) / "obs-multistream-example"
            role = package / "src" / "domain" / "infrastructure"
            role.mkdir(parents=True)
            (role / "stream.rs").write_text("use crate::network::Link;", encoding="utf-8")
            messages = list(workspace.layers(package))
            self.assertTrue(any("external role" in issue for issue in messages), messages)
            self.assertTrue(any("External dependency" in issue for issue in messages), messages)

    def test_pure_domain_can_depend_on_ordinary_types(self):
        with tempfile.TemporaryDirectory() as temporary:
            package = Path(temporary) / "obs-multistream-example"
            domain = package / "src" / "domain"
            domain.mkdir(parents=True)
            (domain / "stream.rs").write_text("use std::time::Duration;", encoding="utf-8")
            self.assertEqual(list(workspace.layers(package)), [])


class ContinuousIntegration(unittest.TestCase):
    def test_runners_and_read_only_checkout(self):
        for name in ("native", "tests"):
            with self.subTest(name=name):
                content = (ROOT / ".github/workflows" / (name + ".yml")).read_text("utf-8")
                for runner in ("ubuntu-latest", "windows-latest", "macos-latest"):
                    self.assertIn("runner: " + runner, content)
                self.assertIn("host: aarch64-apple-darwin", content)
                self.assertNotIn("x86_64-apple-darwin", content)
                self.assertIn("contents: read", content)
                self.assertNotIn("pull_request_target:", content)
                self.assertIn("persist-credentials: false", content)
                self.assertRegex(content, r"actions/checkout@[a-f0-9]{40}\b")

    def test_native_job_exercises_transport_and_native_boundaries(self):
        content = (ROOT / ".github/workflows/native.yml").read_text("utf-8")
        for check in (
            "test-capture.sh",
            "test-dock.sh",
            "test-resolver.sh",
            "test-vaapi-devices.sh",
            "test-nvenc-devices.sh",
            "tests/settings/native_transfer.py",
            "tests/obs/load.py --check-abi",
            "cargo doc --workspace --locked --features native --no-deps",
            'RUSTDOCFLAGS: "-D warnings"',
            "DYLD_FRAMEWORK_PATH",
            "settings_launch -- --ignored",
            "tests/obs/run.sh appearance",
            "tests/credentials/linux-secret-service.sh",
            "tests/rtmp/loopback.py",
            "tests/srt/loopback.py",
            "unittest discover -s tests/obs",
            "cargo test --workspace --locked --features native",
        ):
            with self.subTest(check=check):
                self.assertTrue(check in content, "Missing native CI step " + check)

    def test_dependency_scan_is_automated(self):
        content = (ROOT / ".github/workflows/tests.yml").read_text("utf-8")
        self.assertRegex(content, r"cargo install cargo-audit --version [0-9.]+ --locked")
        self.assertIn("cargo audit", content)


class PlatformIllustrations(unittest.TestCase):
    def test_native_icons_never_use_a_service_brand_to_choose_an_asset(self):
        root = ROOT / "crates" / "obs-multistream-settings" / "src" / "presentation" / "view"
        glyphs = (root / "icons.rs").read_text("utf-8")
        self.assertFalse("Platform::" in glyphs, "A service brand selects the destination icon")
        self.assertNotRegex(glyphs.casefold(), r"chzzk|치지직|54ffcf|00ffa3")
        self.assertIn("mark(target.protocol,", (root / "layout.rs").read_text("utf-8"))
        for file in (ROOT / "crates").rglob("*"):
            if file.is_file() and file.suffix.lower() in {
                ".ai",
                ".svg",
                ".webp",
                ".png",
                ".jpg",
                ".ico",
            }:
                self.assertNotRegex(file.stem.casefold(), r"chzzk|치지직")
