"""Build and inspect an RPM with real ELF fixtures, without installing it."""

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

from scripts.packaging.rpm import build_rpm
from scripts.packaging.templates import TEMPLATES, load_spec, render, values
from scripts.packaging.templates import ROOT


@unittest.skipUnless(
    sys.platform == "linux"
    and platform.machine() in ("x86_64", "aarch64")
    and shutil.which("rpmbuild"),
    "requires the native Linux x86_64 or aarch64 RPM build tools",
)
class RpmTests(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory(dir="/tmp"))).resolve()
        self.database = self.home / "rpmdb"
        self.database.mkdir(mode=0o700)
        self.enterContext(patch.dict(os.environ, HOME=str(self.home), XDG_CONFIG_HOME=str(self.home)))
        work = self.home / "build %{undefined} path"
        self.arch = platform.machine()
        self.dest = work / f"obs-multistream-1.2.3-1.{self.arch}.rpm"
        self.bundle = work / "obs-multistream"
        data = self.bundle / "data"
        (data / "docs/ko").mkdir(parents=True)
        (data / "LICENSE").write_bytes(b"license")
        (data / "docs/ko/THIRD_PARTY.ko.md").write_bytes(b"translated notice")
        shutil.copyfile("/usr/bin/true", self.bundle / "obs-multistream.so")
        shutil.copyfile("/usr/bin/env", self.bundle / "obs-multistream-settings")

    def query(self, *args):
        with self.dest.open("rb") as archive:
            command = ["rpm", "--noplugins", "--dbpath", self.database, "-qp", *args, "-"]
            return subprocess.check_output(command, stdin=archive, text=True)

    def test_both_rpm_targets_install_in_lib64(self):
        templates = TEMPLATES / "rpm"
        for cpu in ("x86_64", "aarch64"):
            context = values("1.2.3", cpu)
            context.update(MODULE="plugin.so", SETTINGS="helper", RESOURCES="data")
            spec = load_spec(templates / "package.toml", context)
            macros = spec["build"]["macros"]
            self.assertIn(f"/usr/lib/rpm/platform/{cpu}-linux/macros", macros)
            text = render(templates / spec["build"]["template"], context)
            self.assertIn(f"ExclusiveArch: {cpu}\n", text)
            self.assertIn("Requires: obs-studio >= 33.0.1\n", text)
            self.assertEqual(context["MIN_OBS"], "33.0.3")
            self.assertIn("%global plugins /usr/lib64/obs-modules/plugins", text)

    def editable_spec(self):
        templates = self.home / "templates/rpm"
        shutil.copytree(ROOT / "packaging/rpm", templates)
        self.enterContext(patch("scripts.packaging.rpm.TEMPLATES", templates.parent))
        return templates / "obs-multistream.spec.in"

    def test_build_uses_a_disposable_rpm_database(self):
        # Check the effective macro after --target reloads the configuration. Some versions
        # skip opening the database entirely when the spec declares no BuildRequires.
        spec = self.editable_spec()
        spec.write_text(
            '%if "%{_dbpath}" != "%{_topdir}/rpmdb"\n'
            "%{error:rpmbuild ignored its private database}\n"
            "%endif\n" + spec.read_text("utf-8"),
            "utf-8",
        )
        build_rpm(self.bundle, self.dest, "1.2.3", 1700000000)

    def test_reproducible_payload_metadata_and_dependencies(self):
        for filename in (self.home / ".rpmmacros", self.home / "rpm/macros"):
            filename.parent.mkdir(exist_ok=True)
            filename.write_text("%_buildhost unexpected-host\n", encoding="utf-8")
        build_rpm(self.bundle, self.dest, "1.2.3", 1700000000)
        second = self.home / "second.rpm"
        build_rpm(self.bundle, second, "1.2.3", 1700000000)
        self.assertEqual(self.dest.read_bytes(), second.read_bytes())
        self.assertEqual(
            self.query("--qf", "%{NAME} %{VERSION} %{RELEASE} %{ARCH} %{BUILDHOST} %{BUILDTIME}"),
            f"obs-multistream 1.2.3 1 {self.arch} localhost 1700000000",
        )
        requires = self.query("--requires").splitlines()
        self.assertIn("obs-studio >= 33.0.1", requires)
        self.assertIn("obs-studio < 34", requires)
        self.assertIn("libc.so.6()(64bit)", requires)
        self.assertIn("libvulkan.so.1()(64bit)", requires)
        self.assertEqual(self.query("--scripts", "--triggers", "--filetriggers"), "")
        files = self.query("--qf", "[%{FILENAMES} %{FILEUSERNAME} %{FILEGROUPNAME} %{FILEMTIMES}\\n]")
        for entry in files.splitlines():
            self.assertTrue(entry.endswith(" root root 1700000000"), entry)

        tree = self.home / "extracted"
        tree.mkdir()
        with self.dest.open("rb") as package:
            archive = subprocess.check_output(["rpm2cpio"], stdin=package)
        subprocess.run(
            ["cpio", "-id", "--quiet", "--no-absolute-filenames", "--no-preserve-owner"],
            input=archive,
            cwd=tree,
            check=True,
        )
        plugins = tree / "usr/lib64/obs-modules/plugins"
        data = tree / "usr/share/obs/obs-modules/plugins/obs-multistream"
        self.assertEqual(
            {path: path.read_bytes() for path in tree.rglob("*") if path.is_file()},
            {
                plugins / "obs-multistream.so": Path("/usr/bin/true").read_bytes(),
                plugins / "obs-multistream-settings": Path("/usr/bin/env").read_bytes(),
                data / "LICENSE": b"license",
                data / "docs/ko/THIRD_PARTY.ko.md": b"translated notice",
            },
        )
        self.assertTrue(os.access(plugins / "obs-multistream-settings", os.X_OK))
        self.assertTrue(os.access(plugins / "obs-multistream.so", os.X_OK))

    def test_reject_macro_in_version_existing_dest_and_wrong_architecture(self):
        with self.assertRaises(ValueError):
            build_rpm(self.bundle, self.dest, "1.2.3%{name}", 0)
        self.dest.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            build_rpm(self.bundle, self.dest, "1.2.3", 0)
        self.assertEqual(self.dest.read_bytes(), b"keep")
        self.dest.unlink()
        with (self.bundle / "obs-multistream.so").open("r+b") as module:
            module.seek(18)
            module.write(b"\xb7\x00" if self.arch == "x86_64" else b"\x3e\x00")
        with self.assertRaisesRegex(ValueError, self.arch):
            build_rpm(self.bundle, self.dest, "1.2.3", 0)
        self.assertFalse(self.dest.exists())

    def test_reject_linked_notice_before_building(self):
        (self.bundle / "data/linked").symlink_to(self.home)
        with self.assertRaisesRegex(ValueError, "symlink"):
            build_rpm(self.bundle, self.dest, "1.2.3", 0)
        self.assertFalse(self.dest.exists())

    def test_rendered_spec_controls_release_dependencies_and_paths(self):
        spec = self.editable_spec()
        spec.write_text(
            spec.read_text("utf-8")
            .replace("Release: @RELEASE@", "Release: 12")
            .replace("obs-modules/plugins", "fixture/plugins")
            .replace("obs-studio >= @MIN_RPM_OBS@", "obs-studio >= 33.0.5"),
            "utf-8",
        )
        build_rpm(self.bundle, self.dest, "1.2.3", 0)
        self.assertEqual(self.query("--qf", "%{RELEASE}"), "12")
        self.assertIn("obs-studio >= 33.0.5", self.query("--requires").splitlines())
        self.assertIn("/usr/lib64/fixture/plugins/obs-multistream.so", self.query("-l").splitlines())


if __name__ == "__main__":
    unittest.main()
