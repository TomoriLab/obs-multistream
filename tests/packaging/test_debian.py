"""Inspect the Debian artifact without installing it or touching a user profile."""

import io
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from scripts.packaging.debian import build_deb
from scripts.packaging.templates import TEMPLATES, load_spec, render, values
from scripts.packaging.templates import ROOT


@unittest.skipUnless(
    sys.platform == "linux"
    and platform.machine() in ("x86_64", "aarch64")
    and shutil.which("dpkg-deb"),
    "requires a Debian-based amd64 or arm64 host",
)
class DebianPackageTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.bundle = self.root / "staged files" / "obs-multistream"
        self.arch = subprocess.check_output(["dpkg", "--print-architecture"], text=True).strip()
        self.multiarch = subprocess.check_output(
            ["dpkg-architecture", "-qDEB_HOST_MULTIARCH"], text=True
        ).strip()
        self.dest = self.root / f"obs-multistream_1.2.3_{self.arch}.deb"
        self.data = self.bundle / "data"
        (self.data / "docs/ko").mkdir(parents=True)
        self.notices = (
            "SOURCE.txt",
            "LICENSE",
            "GPL-3.0.txt",
            "THIRD_PARTY.md",
            "THIRD_PARTY_LICENSES.txt",
            "docs/ko/THIRD_PARTY.ko.md",
        )
        for name in self.notices:
            (self.data / name).write_text(f"Fixture for {name}\n", encoding="utf-8")
        # Use real ELF inputs so dpkg-shlibdeps can inspect the imports before the SDK build.
        shutil.copyfile("/usr/bin/true", self.bundle / "obs-multistream.so")
        shutil.copyfile("/usr/bin/env", self.bundle / "obs-multistream-settings")

    def test_both_debian_layouts_use_the_target_library_directory(self):
        templates = TEMPLATES / "debian"
        for cpu, debian in (("x86_64", "amd64"), ("aarch64", "arm64")):
            context = values("1.2.3", cpu)
            spec = load_spec(templates / "package.toml", context)
            context.update(spec["control"])
            source = render(templates / "source-control.in", context)
            self.assertIn(f"Architecture: {debian}\n", source)
            libdir = f"lib/{cpu}-linux-gnu"
            self.assertEqual(spec["build"]["sdk_libdir"], libdir)
            self.assertEqual(spec["install"]["plugins"], f"usr/{libdir}/obs-modules/plugins")

    def test_debian_layout_metadata_and_reproducibility(self):
        epoch = 1700000000
        build_deb(self.bundle, self.dest, "1.2.3", epoch)
        second = self.root / "second.deb"
        with patch.dict(os.environ, DPKG_ADMINDIR=str(self.root / "unrelated")):
            build_deb(self.bundle, second, "1.2.3", epoch)
        self.assertEqual(self.dest.read_bytes(), second.read_bytes())

        control = self.root / "control"
        subprocess.run(["dpkg-deb", "--control", self.dest, control], check=True)
        self.assertEqual(list(control.iterdir()), [control / "control"])
        fields = subprocess.check_output(["dpkg-deb", "--field", self.dest], text=True)
        self.assertIn("Package: obs-multistream\n", fields)
        self.assertIn(f"Architecture: {self.arch}\n", fields)
        self.assertIn("Version: 1.2.3\n", fields)
        self.assertNotIn(str(self.root), fields)
        depends = subprocess.check_output(["dpkg-deb", "--field", self.dest, "Depends"], text=True)
        self.assertIn("libc6 (>= ", depends)
        self.assertIn("libvulkan1", depends)
        self.check_obs_versions(depends)

        archive = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", self.dest])
        with tarfile.open(fileobj=io.BytesIO(archive)) as payload:
            for entry in payload:
                self.assertEqual((entry.uid, entry.gid, entry.mtime), (0, 0, epoch), entry.name)
                mode = 0o755 if entry.isdir() or entry.name.endswith("-settings") else 0o644
                self.assertEqual(stat.S_IMODE(entry.mode), mode, entry.name)

        tree = self.root / "extract"
        subprocess.run(["dpkg-deb", "--extract", self.dest, tree], check=True)
        plugins = tree / f"usr/lib/{self.multiarch}/obs-modules/plugins"
        data = tree / "usr/share/obs/obs-modules/plugins/obs-multistream"
        copyright_file = tree / "usr/share/doc/obs-multistream/copyright"
        expected = {data / name: self.data / name for name in self.notices}
        for binary in ("obs-multistream.so", "obs-multistream-settings"):
            expected[plugins / binary] = self.bundle / binary
        self.assertEqual(
            {path for path in tree.rglob("*") if not path.is_dir()},
            {*expected, copyright_file},
        )
        for installed, original in expected.items():
            self.assertEqual(installed.read_bytes(), original.read_bytes())
        for name in self.notices:
            if not name.startswith("docs/"):
                self.assertIn((self.data / name).read_bytes(), copyright_file.read_bytes())

    def check_obs_versions(self, depends):
        # Let dpkg evaluate the actual alternative relations against a private status file.
        source = self.root / "source-control"
        source.write_text("Source: obs-multistream\n", encoding="utf-8")
        constraint = ", ".join(d for d in depends.split(", ") if d.startswith("obs-studio"))
        for version, expected in (
            ("33.0.3-1ubuntu1", 0),
            ("1:33.0.3-1local", 0),
            ("32.0.0-1", 1),
            ("1:32.0.0-1", 1),
            ("34.0.0-1", 1),
            ("1:34.0.0-1", 1),
        ):
            (self.root / "status").write_text(
                f"Package: obs-studio\nStatus: install ok installed\nArchitecture: {self.arch}\n"
                f"Version: {version}\n",
                encoding="utf-8",
            )
            result = subprocess.run(
                ["dpkg-checkbuilddeps", "-I", f"--admindir={self.root}", "-d", constraint, source],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, expected, f"{version}: {result.stderr}")

    def test_refuse_wrong_architecture_and_existing_output(self):
        self.dest.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            build_deb(self.bundle, self.dest, "1.2.3", 0)
        self.assertEqual(self.dest.read_bytes(), b"keep")
        self.dest.unlink()
        helper = self.bundle / "obs-multistream-settings"
        with helper.open("r+b") as executable:
            executable.seek(18)
            executable.write(b"\xb7\x00" if self.arch == "amd64" else b"\x3e\x00")
        with self.assertRaisesRegex(ValueError, self.arch):
            build_deb(self.bundle, self.dest, "1.2.3", 0)
        self.assertFalse(self.dest.exists())

    def test_version_cannot_add_control_fields(self):
        with self.assertRaisesRegex(ValueError, "version"):
            build_deb(self.bundle, self.dest, "1.2.3\nX-Test: injected", 0)
        self.assertFalse(self.dest.exists())

    def test_refuse_linked_notice(self):
        (self.data / "linked").symlink_to(self.data / "LICENSE")
        with self.assertRaisesRegex(ValueError, "symlink"):
            build_deb(self.bundle, self.dest, "1.2.3", 0)
        self.assertFalse(self.dest.exists())

    def test_templates_control_metadata_install_paths_and_notice_order(self):
        templates = self.root / "templates/debian"
        shutil.copytree(ROOT / "packaging/debian", templates)
        control = templates / "control.in"
        control.write_text(
            control.read_text("utf-8").replace("Section: video", "Section: misc"), "utf-8"
        )
        layout = templates / "package.toml"
        layout.write_text(
            layout.read_text("utf-8")
            .replace("obs-modules/plugins", "fixture/plugins")
            .replace('"SOURCE.txt", "THIRD_PARTY.md"', '"THIRD_PARTY.md", "SOURCE.txt"'),
            "utf-8",
        )
        with patch("scripts.packaging.debian.TEMPLATES", templates.parent):
            build_deb(self.bundle, self.dest, "1.2.3", 0)
        self.assertEqual(
            subprocess.check_output(["dpkg-deb", "--field", self.dest, "Section"], text=True),
            "misc\n",
        )
        tree = self.root / "extract"
        subprocess.run(["dpkg-deb", "--extract", self.dest, tree], check=True)
        plugins = tree / f"usr/lib/{self.multiarch}/fixture/plugins"
        self.assertTrue((plugins / "obs-multistream.so").is_file())
        self.assertTrue((tree / "usr/share/obs/fixture/plugins/obs-multistream/LICENSE").is_file())
        copyright_file = tree / "usr/share/doc/obs-multistream/copyright"
        first = (self.data / "THIRD_PARTY.md").read_bytes()
        self.assertTrue(copyright_file.read_bytes().startswith(first))

    def test_failed_build_does_not_publish_partial_deb(self):
        def fail_build(command, **kwargs):
            self.assertEqual(command[0], "dpkg-deb")
            Path(command[-1]).write_bytes(b"partial")
            raise subprocess.CalledProcessError(2, command)

        with (
            patch("subprocess.check_output", return_value="shlibs:Depends=libc6\n"),
            patch("subprocess.run", side_effect=fail_build),
            self.assertRaises(subprocess.CalledProcessError),
        ):
            build_deb(self.bundle, self.dest, "1.2.3", 0)
        self.assertEqual(list(self.root.iterdir()), [self.bundle.parent])


if __name__ == "__main__":
    unittest.main()
