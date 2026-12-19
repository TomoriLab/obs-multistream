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
        for platform, machine, preset, arch in [
            ("darwin", "arm64", "macos", "universal"),
            ("win32", "AMD64", "windows-x64", "x64"),
            ("win32", "ARM64", "windows-arm64", "arm64"),
        ]:
            with (
                self.subTest(platform=platform, machine=machine),
                tempfile.TemporaryDirectory() as temp,
            ):
                src = Path(temp) / "source"
                src.mkdir()
                deps = src / ".deps"
                sdk_prefix = Path(temp) / "prefix"
                for name in ("obs-deps", "obs-deps-qt6"):
                    (deps / f"{name}-2026-10-23-{arch}").mkdir(parents=True)
                if arch == "arm64":
                    # OBS configures secondary Windows architectures in the same source tree.
                    (deps / "obs-deps-2026-10-23-x64").mkdir()
                with (
                    patch("platform.machine", return_value=machine),
                    patch.object(sdk, "run") as run,
                ):
                    paths = sdk.build_sdk(src, sdk_prefix, platform)
                commands = [list(call.args) for call in run.call_args_list]
                self.assertIn("--preset", commands[0])
                self.assertIn(preset, commands[0])
                self.assertIn("-DENABLE_BROWSER=OFF", commands[0])
                self.assertIn("-DOBS_VERSION_OVERRIDE=33.0.3", commands[0])
                if platform == "darwin":
                    self.assertIn("-DCMAKE_OSX_ARCHITECTURES=arm64", commands[0])
                if platform == "win32":
                    self.assertIn(src / f"build_{arch}", commands[1])
                    self.assertIn(src / f"build_{arch}", commands[2])
                    self.assertEqual(len(paths), 3)
                self.assertIn("libobs", commands[1])
                self.assertIn("obs-frontend-api", commands[1])
                self.assertIn("Development", commands[2])
                self.assertIn("Release", commands[2])
                self.assertIn(sdk_prefix, paths)
                self.assertIn(deps / f"obs-deps-qt6-2026-10-23-{arch}", paths)

    def test_linux_arm64_builds_only_the_sdk_from_verified_sources(self):
        with (
            tempfile.TemporaryDirectory() as temp,
            patch.object(sdk.sys, "platform", "linux"),
            patch("platform.machine", return_value="aarch64"),
            patch.object(sdk, "download") as download,
            patch.object(sdk.tarfile, "open"),
            patch.object(sdk, "run") as run,
        ):
            root = Path(temp) / "private build"
            prefix = root / "sdk"

            def install(*command, **kwargs):
                if "--install" in command:
                    for target in ("libobs", "obs-frontend-api"):
                        config = prefix / "lib/aarch64-linux-gnu/cmake" / target
                        config.mkdir(parents=True)
                        (config / f"{target}Config.cmake").touch()

            run.side_effect = install
            self.assertEqual(sdk.prepare(root), [prefix])
            download.assert_called_once_with(
                root / "OBS-Studio-33.0.3-Sources.tar.gz", sdk.SOURCES_SHA256
            )
            configure, build, install = [call.args for call in run.call_args_list]
            for option in (
                "-DCMAKE_BUILD_TYPE=Release",
                "-DHAS_INTERPROCEDURAL_OPTIMIZATION=OFF",
                f"-DCMAKE_INSTALL_PREFIX={prefix}",
                "-DCMAKE_INSTALL_LIBDIR=lib/aarch64-linux-gnu",
                "-DENABLE_CORE_MODULES=OFF",
                "-DENABLE_FRONTEND=OFF",
                "-DENABLE_PULSEAUDIO=OFF",
                "-DENABLE_WAYLAND=ON",
            ):
                self.assertIn(option, configure)
            self.assertEqual(build[build.index("--target") + 1 :], ("libobs", "obs-frontend-api"))
            self.assertEqual(install[install.index("--component") + 1], "Development")
            self.assertEqual(install[install.index("--prefix") + 1], prefix)

    def test_missing_private_cmake_export_cannot_fall_back_to_system_obs(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(sdk, "run"):
            root = Path(temp)
            with self.assertRaisesRegex(ValueError, "libobsConfig.cmake"):
                sdk.build_sdk(root / "source", root / "sdk", "linux")

    def test_windows_arm64_requires_both_dependencies_for_the_target(self):
        with (
            tempfile.TemporaryDirectory() as temp,
            patch("platform.machine", return_value="ARM64"),
            patch.object(sdk, "run"),
        ):
            source = Path(temp)
            for name in ("obs-deps-1-arm64", "obs-deps-2-arm64", "obs-deps-qt6-1-x64"):
                (source / ".deps" / name).mkdir(parents=True)
            with self.assertRaisesRegex(ValueError, "Qt"):
                sdk.build_sdk(source, source / "sdk", "win32")

    def test_linux_x86_64_extracts_only_the_pinned_ubuntu_package(self):
        with (
            tempfile.TemporaryDirectory() as temp,
            patch.object(sdk.sys, "platform", "linux"),
            patch("platform.machine", return_value="x86_64"),
            patch.object(sdk, "download") as download,
            patch.object(sdk, "run") as run,
        ):
            root = Path(temp) / "private sdk"
            package = root / "OBS-Studio-33.0.3-Ubuntu-26.04-x86_64.deb"
            self.assertEqual(sdk.prepare(root), [root / "sdk/usr/local"])
            download.assert_called_once_with(package, sdk.UBUNTU_SHA256)
            run.assert_called_once_with("dpkg-deb", "--extract", package, root / "sdk")

    def test_rejects_unsupported_hosts_before_downloading(self):
        for host, machine in (("darwin", "x86_64"), ("linux", "riscv64"), ("win32", "i386")):
            with (
                self.subTest(host=host, machine=machine),
                tempfile.TemporaryDirectory() as temp,
                patch.object(sdk.sys, "platform", host),
                patch("platform.machine", return_value=machine),
                patch.object(sdk, "download") as download,
            ):
                with self.assertRaisesRegex(ValueError, machine):
                    sdk.prepare(Path(temp) / "build")
                download.assert_not_called()

    def test_no_reuse_of_prepopulated_workspace(self):
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory)
            with patch.object(sdk, "run") as run:
                with self.assertRaises(FileExistsError):
                    sdk.prepare(destination)
                run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
