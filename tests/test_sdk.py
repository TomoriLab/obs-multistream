"""Keep build inputs pinned without touching GitHub or configuring real toolchains."""

import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts import prepare_obs_sdk as sdk


class ObsSdkTests(unittest.TestCase):
    def test_download_requires_pinned_digest(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "source.tar.gz"
            digest = hashlib.sha256(b"test").hexdigest()
            # Simulate a successful transfer so a mismatched digest must stop the build.
            with patch.object(sdk, "run"):
                path.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    sdk.download(path, digest)
                path.write_bytes(b"test")
                sdk.download(path, digest)

    def test_source_builds_use_native_presets_and_install_development(self):
        for platform, preset, arch in [
            ("darwin", "macos", "universal"),
            ("win32", "windows-x64", "x64"),
        ]:
            with self.subTest(platform=platform), tempfile.TemporaryDirectory() as temp:
                src = Path(temp) / "source"
                src.mkdir()
                deps = src / ".deps"
                sdk_prefix = Path(temp) / "prefix"
                for name in ("obs-deps", "obs-deps-qt6"):
                    (deps / f"{name}-2026-10-23-{arch}").mkdir(parents=True)
                with patch.object(sdk, "run") as run:
                    paths = sdk.build_sdk(src, sdk_prefix, platform)
                commands = [list(call.args) for call in run.call_args_list]
                self.assertIn("--preset", commands[0])
                self.assertIn(preset, commands[0])
                self.assertIn("-DENABLE_BROWSER=OFF", commands[0])
                self.assertIn("-DOBS_VERSION_OVERRIDE=33.0.3", commands[0])
                if platform == "darwin":
                    self.assertIn("-DCMAKE_OSX_ARCHITECTURES=arm64", commands[0])
                self.assertIn("libobs", commands[1])
                self.assertIn("obs-frontend-api", commands[1])
                self.assertIn("Development", commands[2])
                self.assertIn("Release", commands[2])
                self.assertIn(sdk_prefix, paths)
                self.assertIn(deps / f"obs-deps-qt6-2026-10-23-{arch}", paths)

    def test_no_reuse_of_prepopulated_workspace(self):
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory)
            with patch.object(sdk, "run") as run:
                with self.assertRaises(FileExistsError):
                    sdk.prepare(destination)
                run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
