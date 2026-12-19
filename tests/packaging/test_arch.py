"""Check a real makepkg output without installing the package."""

import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from scripts.packaging.arch import build_arch
from scripts.packaging.templates import load_spec, render, values
from scripts.packaging.templates import ROOT


@unittest.skipUnless(
    sys.platform == "linux"
    and platform.machine() in ("x86_64", "aarch64")
    and os.geteuid() != 0
    and all(shutil.which(tool) for tool in ("makepkg", "pacman", "bsdtar", "fakeroot", "zstd")),
    "requires unprivileged x86_64 or aarch64 Linux with makepkg, pacman, bsdtar, fakeroot and zstd",
)
class ArchPackageTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.bundle = self.root / "build files/obs-multistream"
        self.dest = self.root / f"obs-multistream-1.2.3-1-{platform.machine()}.pkg.tar.zst"
        self.data = self.bundle / "data"
        (self.data / "docs/ko").mkdir(parents=True)
        self.notices = (
            "LICENSE",
            "GPL-3.0.txt",
            "SOURCE.txt",
            "THIRD_PARTY.md",
            "THIRD_PARTY_LICENSES.txt",
            "docs/ko/THIRD_PARTY.ko.md",
        )
        for name in self.notices:
            (self.data / name).write_text(f"Fixture for {name}\n", encoding="utf-8")
        shutil.copy("/usr/bin/true", self.bundle / "obs-multistream.so")
        shutil.copy("/usr/bin/env", self.bundle / "obs-multistream-settings")

    def test_native_package_contents_and_metadata(self):
        # Local makepkg configuration must not affect the output or expose a developer's name.
        with patch.dict(os.environ, PKGDEST=str(self.root), PACKAGER="local identity", PKGEXT=".zip"):
            build_arch(self.bundle, self.dest, "1.2.3", 1700000000)
        self.assertEqual(self.dest.read_bytes()[:4], b"\x28\xb5\x2f\xfd")
        tree = self.root / "extracted"
        tree.mkdir()
        subprocess.run(["bsdtar", "-xf", self.dest, "-C", tree], check=True)
        info = (tree / ".PKGINFO").read_text("utf-8").splitlines()
        for field in (
            "pkgname = obs-multistream",
            "pkgver = 1.2.3-1",
            f"arch = {platform.machine()}",
            "builddate = 1700000000",
            "license = Apache-2.0 AND GPL-3.0-only",
            "depend = obs-studio>=33.0.3",
            "depend = obs-studio<34",
            "depend = qt6-base",
            "depend = libxkbcommon-x11",
            "depend = vulkan-icd-loader",
        ):
            self.assertIn(field, info)
        build = (tree / ".BUILDINFO").read_text("utf-8")
        self.assertNotIn("local identity", build)
        self.assertNotIn("installed = ", build)
        self.assertNotIn(str(self.root), build)
        self.assertIn("options = !strip", build)
        self.assertIn("packager = Euiseo Cha <escha@zeroday0619.dev>", build)
        self.assertTrue((ROOT / "packaging/arch/PKGBUILD.in").is_file())
        self.assertFalse((ROOT / "packaging/arch/PKGBUILD").exists())
        plugins = tree / "usr/lib/obs-modules/plugins"
        data = tree / "usr/share/obs/obs-modules/plugins/obs-multistream"
        licenses = tree / "usr/share/licenses/obs-multistream"
        files = {data / name: self.data / name for name in self.notices}
        for name in ("LICENSE", "GPL-3.0.txt", "THIRD_PARTY_LICENSES.txt"):
            files[licenses / name] = self.data / name
        for name in ("obs-multistream.so", "obs-multistream-settings"):
            files[plugins / name] = self.bundle / name
        self.assertEqual(
            {path for path in tree.rglob("*") if not path.is_dir()},
            {*files, tree / ".PKGINFO", tree / ".BUILDINFO", tree / ".MTREE"},
        )
        for deployed, source in files.items():
            self.assertEqual(deployed.read_bytes(), source.read_bytes())
            self.assertFalse(deployed.is_symlink())
            self.assertEqual(
                deployed.stat().st_mode & 0o777, 0o755 if deployed.parent == plugins else 0o644
            )
            self.assertEqual(deployed.stat().st_mtime, 1700000000)

    def test_recipes_match_arch_and_arch_linux_arm(self):
        templates = ROOT / "packaging/arch"
        for arch in ("x86_64", "aarch64"):
            with self.subTest(arch=arch):
                fields = values("1.2.3", arch)
                config = load_spec(templates / "package.toml", fields)["makepkg_config"]
                recipe = render(templates / "PKGBUILD.in", {**fields, "SHA256": "0" * 64})
                self.assertIn(f"CARCH={arch}\n", config)
                self.assertIn(f"arch=('{arch}')", recipe)

    def test_mixed_architecture_binaries(self):
        wrong_machine = 183 if platform.machine() == "x86_64" else 62
        with (self.bundle / "obs-multistream.so").open("r+b") as module:
            module.seek(18)
            module.write(wrong_machine.to_bytes(2, "little"))
        with self.assertRaisesRegex(ValueError, platform.machine()):
            build_arch(self.bundle, self.dest, "1.2.3", 0)

    def test_invalid_or_uncontrolled_inputs_never_reach_makepkg(self):
        with patch("subprocess.run") as run:
            self.dest.write_bytes(b"keep")
            with self.assertRaises(FileExistsError):
                build_arch(self.bundle, self.dest, "1.2.3", 0)
            self.assertEqual(self.dest.read_bytes(), b"keep")
            self.dest.unlink()
            with self.assertRaises(ValueError):
                build_arch(self.bundle, self.dest, "1.2.3\nunexpected=1", 0)
            alias = self.root / "linked bundle"
            alias.symlink_to(self.bundle, target_is_directory=True)
            with self.assertRaises(ValueError):
                build_arch(alias, self.dest, "1.2.3", 0)
            extra = self.data / ".INSTALL"
            extra.touch()
            with self.assertRaises(ValueError):
                build_arch(self.bundle, self.dest, "1.2.3", 0)
            extra.unlink()
            (self.data / "LICENSE").unlink()
            (self.data / "LICENSE").symlink_to(self.data / "SOURCE.txt")
            with self.assertRaises(ValueError):
                build_arch(self.bundle, self.dest, "1.2.3", 0)
            (self.data / "LICENSE").unlink()
            (self.data / "LICENSE").write_text("fixture", encoding="utf-8")
            (self.bundle / "obs-multistream-settings").write_bytes(b"not an ELF")
            with self.assertRaises(ValueError):
                build_arch(self.bundle, self.dest, "1.2.3", 0)
            run.assert_not_called()
            self.assertFalse(self.dest.exists())


if __name__ == "__main__":
    unittest.main()
