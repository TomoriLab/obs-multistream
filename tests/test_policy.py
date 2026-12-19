"""Exercise the workspace rules and the CI entry points that cover native boundaries."""

from pathlib import Path
import re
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
    def test_native_job_checks_both_packages_without_publishing(self):
        content = (ROOT / ".github/workflows/native.yml").read_text("utf-8")
        build, _, verification = content.partition("for profile in debug release; do")
        self.assertIn("run: cargo native-release", build)
        self.assertNotIn("contents: write", content)
        self.assertNotIn("gh release", content)
        for check in (
            'staging="$RUNNER_TEMP/staged-$profile"',
            '-m scripts.packaging.stage --profile "$profile" --output "$staging"',
            'tests/obs/load.py --check-abi "$staging/$module_path"',
            'plutil -lint "$contents/Info.plist"',
            "for binary in obs-multistream obs-multistream-settings",
            'test "$(lipo -archs "$contents/MacOS/$binary")" = arm64',
        ):
            with self.subTest(check=check):
                self.assertIn(check, verification)

    def test_runners_and_read_only_checkout(self):
        for name in ("native", "tests"):
            with self.subTest(name=name):
                content = (ROOT / ".github/workflows" / (name + ".yml")).read_text("utf-8")
                for runner, target in (
                    ("ubuntu-latest", "x86_64-unknown-linux-gnu"),
                    ("ubuntu-26.04-arm", "aarch64-unknown-linux-gnu"),
                    ("windows-latest", "x86_64-pc-windows-msvc"),
                    ("windows-11-arm", "aarch64-pc-windows-msvc"),
                    ("macos-latest", "aarch64-apple-darwin"),
                ):
                    self.assertRegex(content, rf"runner: {runner}\s+host: {target}\b")
                self.assertNotIn("x86_64-apple-darwin", content)
                self.assertIn("contents: read", content)
                self.assertNotIn("pull_request_target:", content)
                self.assertIn("persist-credentials: false", content)
                self.assertRegex(content, r"actions/checkout@[a-f0-9]{40}\b")

    def test_all_jobs_use_the_github_hosted_runner_matrix(self):
        labels = {
            "ubuntu-latest",
            "ubuntu-26.04-arm",
            "windows-latest",
            "windows-11-arm",
            "macos-latest",
        }
        for path in (ROOT / ".github/workflows").glob("*.yml"):
            text = path.read_text("utf-8")
            with self.subTest(workflow=path.name):
                jobs = re.findall(r"^\s*runs-on:\s*(.+)$", text, re.MULTILINE)
                self.assertTrue(jobs)
                self.assertTrue(set(jobs) <= labels | {"${{ matrix.runner }}"})
                if "${{ matrix.runner }}" in jobs:
                    self.assertEqual(
                        set(re.findall(r"^\s*- runner: (\S+)", text, re.MULTILINE)), labels
                    )
        for config in (ROOT / ".github").glob("actionlint.y*ml"):
            self.assertNotIn("self-hosted-runner:", config.read_text("utf-8"))

    def test_distribution_is_checked_before_upload_without_release_permissions(self):
        content = (ROOT / ".github/workflows/native.yml").read_text("utf-8")
        before, _, after = content.partition("uses: actions/upload-artifact@")
        self.assertRegex(after, r"^[a-f0-9]{40}\b")
        for action in (
            "unittest discover -s tests/packaging",
            "-m scripts.packaging --output",
            "tests/packaging/verify.py",
            "tests/packaging/windows.ps1",
            "tests/packaging/macos.sh",
            "github.event_name != 'pull_request'",
        ):
            with self.subTest(action=action):
                self.assertIn(action, before)
        self.assertIn("if-no-files-found: error", after)
        self.assertIn("compression-level: 0", after)
        self.assertNotIn("contents: write", content)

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
            "libegl-dev",
            "libdrm-dev",
            "wayland-protocols",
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
            "cargo rustc --locked -p obs-multistream-plugin --features native --test queue -- -C link-arg=-fuse-ld=bfd",
        ):
            with self.subTest(check=check):
                self.assertTrue(check in content, "Missing native CI step " + check)

    def security_workflow(self, name):
        content = (ROOT / ".github/workflows" / (name + ".yml")).read_text("utf-8")
        self.assertIn("pull_request:", content)
        self.assertNotIn("pull_request_target:", content)
        self.assertNotIn("secrets.", content)
        self.assertNotIn("continue-on-error:", content)
        self.assertIn("runs-on: ubuntu-latest", content)
        self.assertIn("contents: read", content)
        self.assertNotIn("write-all", content)
        actions = re.findall(r"\buses:\s*([^\s]+)", content)
        self.assertTrue(actions)
        for action in actions:
            self.assertRegex(action, r"^[\w./-]+@[a-f0-9]{40}$")
        return content

    def test_codeql_builds_the_native_bridge_and_checks_each_source_language(self):
        content = self.security_workflow("codeql")
        self.assertIn("push:", content)
        self.assertIn("persist-credentials: false", content)
        self.assertIn("workflow_dispatch:", content)
        self.assertEqual(re.findall(r"([\w-]+): write\b", content), ["security-events"])
        languages = re.findall(r"- language: ([a-z-]+)\s+build-mode: ([a-z]+)", content)
        self.assertCountEqual(
            languages, [("actions", "none"), ("python", "none"), ("rust", "none"), ("c-cpp", "manual")]
        )
        self.assertIn("rustup toolchain install 1.100.1", content)
        self.assertIn("queries: security-extended", content)
        self.assertIn("languages: ${{ matrix.language }}", content)
        self.assertIn("build-mode: ${{ matrix.build-mode }}", content)
        self.assertIn("category: /language:${{ matrix.language }}", content)
        init = content.index("github/codeql-action/init@")
        build = content.index("--target oms_bridge")
        analyze = content.index("github/codeql-action/analyze@")
        self.assertLess(init, build)
        self.assertLess(build, analyze)
        self.assertIn("scripts/prepare_obs_sdk.py", content)
        self.assertIn("crates/obs-multistream-plugin/native", content)
        pins = re.findall(r"github/codeql-action/(?:init|analyze)@([a-f0-9]{40})", content)
        self.assertEqual(len(pins), 2)
        self.assertEqual(len(set(pins)), 1)

    def test_dependency_review_checks_new_packages_with_read_only_permissions(self):
        content = self.security_workflow("dependency-review")
        self.assertEqual(re.findall(r"([\w-]+): write\b", content), [])
        self.assertNotIn("push:", content)
        self.assertNotIn("actions/checkout@", content)
        self.assertRegex(content, r"actions/dependency-review-action@[a-f0-9]{40}\b")
        for setting in (
            "fail-on-severity: low",
            "vulnerability-check: true",
            "license-check: true",
            "warn-only: false",
            "comment-summary-in-pr: never",
            "show-openssf-scorecard: false",
            "show-patched-versions: true",
        ):
            with self.subTest(setting=setting):
                self.assertIn(setting, content)
        self.assertRegex(
            content,
            r"fail-on-scopes:\s*runtime,\s*development,\s*unknown\b",
        )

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
