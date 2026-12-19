from pathlib import Path
import os
import plistlib
import stat
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

REPO_ROOT = Path(__file__).resolve().parents[2]
WORKSPACE_VERSION = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text("utf-8"))["workspace"][
    "package"
]["version"]


class PackageScriptTests(unittest.TestCase):
    def run_cli(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, "-m", "scripts.packaging.stage", *args],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )

    def stage_inputs(
        self, target: Path, profile: str, plugin: str, settings: str
    ) -> tuple[bytes, bytes]:
        (profile_dir := target / profile).mkdir(parents=True, exist_ok=True)
        plugin_bytes, settings_bytes = f"plugin-{profile}".encode(), f"settings-{profile}".encode()
        (profile_dir / plugin).write_bytes(plugin_bytes)
        (profile_dir / settings).write_bytes(settings_bytes)
        return plugin_bytes, settings_bytes

    def collect_tree(self, root: Path) -> dict[str, bytes | None]:
        # Include directories as None so empty data/ and Resources/ folders are verified.
        return {
            path.relative_to(root).as_posix(): path.read_bytes() if path.is_file() else None
            for path in sorted(root.rglob("*"))
        }

    def assert_posix_executable(self, *paths: Path) -> None:
        if os.name == "posix":
            for path in paths:
                self.assertTrue(bool(path.stat().st_mode & stat.S_IXUSR), str(path))

    def test_linux_release_and_windows_debug_with_spaces(self) -> None:
        cases = [
            (
                "linux",
                "release",
                "libobs_multistream_plugin.so",
                "obs-multistream-settings",
                "obs-multistream.so",
                "obs-multistream-settings",
            ),
            (
                "windows",
                "debug",
                "obs_multistream_plugin.dll",
                "obs-multistream-settings.exe",
                "obs-multistream.dll",
                "obs-multistream-settings.exe",
            ),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "target dir"
            for platform, profile, src_plugin, src_settings, dst_plugin, dst_settings in cases:
                plugin_bytes, settings_bytes = self.stage_inputs(
                    target, profile, src_plugin, src_settings
                )
                out_dir = Path(tmp) / f"{platform} {profile} out"
                res = self.run_cli(
                    "--target-dir",
                    str(target),
                    "--profile",
                    profile,
                    "--platform",
                    platform,
                    "--output",
                    str(out_dir),
                )
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(
                    self.collect_tree(out_dir),
                    {
                        "obs-multistream": None,
                        "obs-multistream/data": None,
                        "obs-multistream/data/LICENSE": (REPO_ROOT / "LICENSE").read_bytes(),
                        "obs-multistream/data/THIRD_PARTY.md": (
                            REPO_ROOT / "THIRD_PARTY.md"
                        ).read_bytes(),
                        "obs-multistream/data/docs": None,
                        "obs-multistream/data/docs/ko": None,
                        "obs-multistream/data/docs/ko/THIRD_PARTY.ko.md": (
                            REPO_ROOT / "docs/ko/THIRD_PARTY.ko.md"
                        ).read_bytes(),
                        f"obs-multistream/{dst_plugin}": plugin_bytes,
                        f"obs-multistream/{dst_settings}": settings_bytes,
                    },
                )
                if platform == "linux":
                    self.assert_posix_executable(
                        out_dir / "obs-multistream" / dst_plugin,
                        out_dir / "obs-multistream" / dst_settings,
                    )

    def test_macos_bundle_plist_determinism_and_no_host_paths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "mac target"
            plugin_bytes, settings_bytes = self.stage_inputs(
                target, "release", "libobs_multistream_plugin.dylib", "obs-multistream-settings"
            )
            out_a, out_b = Path(tmp) / "mac out a", Path(tmp) / "mac out b"
            for out_dir in (out_a, out_b):
                res = self.run_cli(
                    "--target-dir",
                    str(target),
                    "--profile",
                    "release",
                    "--platform",
                    "macos",
                    "--output",
                    str(out_dir),
                )
                self.assertEqual(res.returncode, 0, res.stderr)
            tree = self.collect_tree(out_a)
            self.assertEqual(tree, self.collect_tree(out_b))
            contents = "obs-multistream.plugin/Contents"
            self.assertEqual(
                set(tree),
                {
                    "obs-multistream.plugin",
                    contents,
                    f"{contents}/Info.plist",
                    f"{contents}/MacOS",
                    f"{contents}/Resources/LICENSE",
                    f"{contents}/Resources/THIRD_PARTY.md",
                    f"{contents}/Resources/docs",
                    f"{contents}/Resources/docs/ko",
                    f"{contents}/Resources/docs/ko/THIRD_PARTY.ko.md",
                    f"{contents}/MacOS/obs-multistream",
                    f"{contents}/MacOS/obs-multistream-settings",
                    f"{contents}/Resources",
                },
            )
            for notice in ("LICENSE", "THIRD_PARTY.md", "docs/ko/THIRD_PARTY.ko.md"):
                self.assertEqual(
                    tree[f"{contents}/Resources/{notice}"], (REPO_ROOT / notice).read_bytes()
                )
            self.assertEqual(tree[f"{contents}/MacOS/obs-multistream"], plugin_bytes)
            self.assertEqual(tree[f"{contents}/MacOS/obs-multistream-settings"], settings_bytes)
            self.assert_posix_executable(
                out_a / contents / "MacOS/obs-multistream",
                out_a / contents / "MacOS/obs-multistream-settings",
            )
            plist = plistlib.loads(tree[f"{contents}/Info.plist"] or b"")
            expected_plist = {
                "CFBundleDevelopmentRegion": "en",
                "CFBundleInfoDictionaryVersion": "6.0",
                "CFBundleName": "obs-multistream",
                "CFBundleDisplayName": "OBS Multistream",
                "CFBundleSupportedPlatforms": ["MacOSX"],
                "CFBundleExecutable": "obs-multistream",
                "CFBundlePackageType": "BNDL",
                "CFBundleIdentifier": "dev.tomorilab.obs-multistream",
                "LSMinimumSystemVersion": "13.0",
                "CFBundleShortVersionString": WORKSPACE_VERSION,
                "CFBundleVersion": WORKSPACE_VERSION,
            }
            self.assertEqual({key: plist.get(key) for key in expected_plist}, expected_plist)
            host_bytes = tuple(str(path).encode() for path in (target, out_a, REPO_ROOT))
            for content in filter(None, tree.values()):
                self.assertFalse(any(host in content for host in host_bytes))

    def test_refusal_before_partial_output_and_preservation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base, target = Path(tmp), Path(tmp) / "target"
            (base / "unrelated").mkdir()
            (unrelated := base / "unrelated" / "keep.txt").write_bytes(b"keep")
            (target / "release").mkdir(parents=True)
            (target / "release" / "libobs_multistream_plugin.so").write_bytes(b"plugin")
            settings = target / "release" / "obs-multistream-settings"

            def run_linux(out: Path) -> subprocess.CompletedProcess[str]:
                return self.run_cli(
                    "--target-dir", str(target), "--platform", "linux", "--output", str(out)
                )

            # Missing, empty, and symlinked inputs must fail before creating --output.
            invalid_cases = [
                ("missing", lambda: None),
                ("empty", lambda: settings.write_bytes(b"")),
            ]
            if os.name == "posix":
                (real_bin := base / "real-settings").write_bytes(b"real")
                invalid_cases.append(
                    ("symlink", lambda: (settings.unlink(), settings.symlink_to(real_bin)))
                )
            for name, prepare in invalid_cases:
                prepare()
                out_dir = base / f"{name} out"
                self.assertNotEqual(run_linux(out_dir).returncode, 0)
                self.assertFalse(os.path.lexists(out_dir))
            settings.unlink(missing_ok=True)
            settings.write_bytes(b"settings")
            (existing := base / "existing out").mkdir()
            (existing / "sentinel.txt").write_bytes(b"untouched")
            self.assertNotEqual(run_linux(existing).returncode, 0)
            self.assertEqual(self.collect_tree(existing), {"sentinel.txt": b"untouched"})
            if os.name == "posix":
                # Dangling symlinks count as existing outputs and must not be followed.
                dangling_target, dangling_out = base / "missing target", base / "dangling out"
                dangling_out.symlink_to(dangling_target)
                self.assertNotEqual(run_linux(dangling_out).returncode, 0)
                self.assertTrue(dangling_out.is_symlink() and not os.path.lexists(dangling_target))
            self.assertEqual(unrelated.read_bytes(), b"keep")

    def test_source_date_epoch_and_failed_staging(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            target, output = Path(tmp) / "target", Path(tmp) / "stage"
            self.stage_inputs(
                target, "release", "libobs_multistream_plugin.so", "obs-multistream-settings"
            )
            for invalid in ("yesterday", "9" * 40):
                with patch.dict(os.environ, SOURCE_DATE_EPOCH=invalid):
                    result = self.run_cli(
                        "--platform", "linux", "--target-dir", str(target), "--output", str(output)
                    )
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(output.exists())
                self.assertNotIn("Traceback", result.stderr)
            with patch.dict(os.environ, SOURCE_DATE_EPOCH="1700000000"):
                result = self.run_cli(
                    "--platform", "linux", "--target-dir", str(target), "--output", str(output)
                )
            self.assertEqual(result.returncode, 0, result.stderr)
            for staged in [output, *output.rglob("*")]:
                self.assertEqual(int(staged.stat().st_mtime), 1700000000)
                if os.name == "posix":
                    mode = (
                        0o644
                        if staged.name in ("LICENSE", "THIRD_PARTY.md", "THIRD_PARTY.ko.md")
                        else 0o755
                    )
                    self.assertEqual(stat.S_IMODE(staged.stat().st_mode), mode)


if __name__ == "__main__":
    unittest.main()
