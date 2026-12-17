"""Use Git's pattern engine to check ignored local state and tracked project inputs."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class IgnoreRules(unittest.TestCase):
    def ignored(self, paths):
        # Use an isolated Git directory so these checks also work on an extracted source archive.
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
            env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
            (folder / ".gitignore").write_bytes((ROOT / ".gitignore").read_bytes())
            subprocess.run(["git", "init", "-q", "--template="], env=env, cwd=folder, check=True)
            process = subprocess.run(
                [
                    "git",
                    "-c",
                    "core.excludesFile=" + os.devnull,
                    "check-ignore",
                    "--no-index",
                    "--stdin",
                    "-z",
                ],
                input=b"\0".join(path.encode() for path in paths) + b"\0",
                cwd=folder,
                env=env,
                capture_output=True,
            )
            self.assertIn(process.returncode, (0, 1), process.stderr)
            return set(filter(None, process.stdout.decode().split("\0")))

    def test_local_builds_editor_state_and_private_files_are_ignored(self):
        paths = {
            "target/debug/plugin.so",
            "crates/obs-multistream-plugin/target/debug/binary",
            "target/dist/bundle.tar.gz",
            "dist/obs-multistream.plugin/Contents/Info.plist",
            "crates/obs-multistream-plugin/native/cmake-build-debug/Makefile",
            "crates/obs-multistream-plugin/native/CMakeFiles/cache",
            "build.ninja",
            "CMakeUserPresets.json",
            "compile_commands.json",
            "test.dll",
            "debug/foo.pdb",
            "obs-multistream.plugin/Contents/MacOS/obs-multistream",
            "plugin.so.30",
            "profiles/.obs-multistream-id",
            "basic/profiles/Local/service.json",
            "obs-studio/plugin_config/obs-multistream/profiles/example.json",
            ".obs-multistream-123.tmp",
            ".cargo/credentials.toml",
            ".cargo/credentials",
            ".env",
            ".env.local",
            ".env.production",
            "tls/server.key",
            "tls/cert.pem",
            "certs/signing.p12",
            "windows/signing.pfx",
            ".vscode/settings.json",
            ".idea/workspace.xml",
            ".vs/cache.bin",
            "mac/xcuserdata/debug",
            "docs/.DS_Store",
            "Thumbs.db",
            "tests/obs/__pycache__/load.pyc",
            ".venv/pyvenv.cfg",
            ".ruff_cache/index",
            "session.log",
            "recording.mkv",
            "received.flv",
            "tests/srt/fixture.ts",
            "capture.wav",
            "crash.dmp",
            "report.profraw",
            "locale.mo",
        }
        self.assertEqual(self.ignored(paths), paths)

    def test_reviewable_sources_and_synthetic_fixtures_remain_visible(self):
        paths = {
            ".cargo/config.toml",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".env.example",
            ".vscode/extensions.json",
            ".github/workflows/codeql.yml",
            "crates/obs-multistream-plugin/native/CMakeLists.txt",
            "CMakePresets.json",
            "crates/obs-multistream-profiles/src/storage/file.rs",
            "docs/en/verification.md",
            "docs/ko/README.ko.md",
            "docs/screenshots/gpu-menu-ko.png",
            "tests/fixtures/dual-stream.tsv",
            "tests/fixtures/sample.mkv",
            "tests/fixtures/media/sync.wav",
            "tests/fixtures/service.json",
            "tests/fixtures/settings.json",
            "tests/obs/test-capture.sh",
            "scripts/example.ts",
            "i18n/jp/crates/obs-multistream-plugin/src/runtime/mod.po",
        }
        self.assertEqual(self.ignored(paths), set())
