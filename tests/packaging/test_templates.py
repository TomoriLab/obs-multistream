"""Keep packaging metadata declarative and reject incomplete substitutions."""

from pathlib import Path
import tempfile
import unittest

from scripts.packaging.templates import (
    TEMPLATES,
    load_spec,
    machine_arch,
    manifest,
    render,
    safe_path,
    values,
)


class PackagingTemplates(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.template = self.folder / "file.in"

    def test_repeated_fields_and_other_build_dialects_are_preserved(self):
        self.template.write_text("@NAME@:@VERSION@ @NAME@ %{_libdir} {app} @rpath/x\n", "utf-8")
        self.assertEqual(
            render(self.template, values("1.2.3")),
            "obs-multistream:1.2.3 obs-multistream %{_libdir} {app} @rpath/x\n",
        )

    def test_bad_field_values_do_not_become_install_instructions(self):
        self.template.write_text("@NAME@", "utf-8")
        for data in ({}, {"NAME": "a\n[Run]"}, {"NAME": "@OTHER@"}, {"NAME": "a\0b"}):
            with self.subTest(data=data), self.assertRaises(ValueError):
                render(self.template, data)

    def test_paths_cannot_escape_staging(self):
        for path in ("", "/tmp/dir", "../bin", "data/./test", "data//bin", "c:/a", r"..\test", "a\nb"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                safe_path(path)
        self.assertEqual(safe_path("Contents/MacOS"), Path("Contents/MacOS"))

    def test_toml_substitution_preserves_data_types(self):
        self.template.write_text('[group]\nfiles=["@NAME@.so","@VERSION@"]\nflag=true\nid=1\n', "utf-8")
        section = load_spec(self.template, values("2.0.1"))["group"]
        self.assertEqual(section, {"files": ["obs-multistream.so", "2.0.1"], "flag": True, "id": 1})

    def test_packaging_tree_has_no_python_implementations(self):
        self.assertTrue((TEMPLATES / "manifest.toml").is_file())
        self.assertFalse(list(TEMPLATES.rglob("*.py")))
        for target in ("arch", "debian", "rpm", "macos", "windows"):
            self.assertTrue((TEMPLATES / target).is_dir())
        self.assertFalse((TEMPLATES / "archlinux").exists())
        self.assertTrue((TEMPLATES / "arch/pacman.in").is_file())

    def test_native_platforms_resolve_matching_architectures(self):
        for arch, win, deb, machine in (
            ("x86_64", "x64", "amd64", "62"),
            ("aarch64", "arm64", "arm64", "183"),
        ):
            with self.subTest(arch=arch):
                config = manifest("1.2.3", arch)["platform"]
                self.assertEqual(config["windows"]["target"], f"{arch}-pc-windows-msvc")
                self.assertIn(f"-windows-{win}-", config["windows"]["installer"])
                self.assertEqual(config["linux"]["target"], f"{arch}-unknown-linux-gnu")
                self.assertIn(f"_{deb}.deb", config["linux"]["debian"])
                self.assertIn(f".{arch}.rpm", config["linux"]["rpm"])
                self.assertIn(f"-{arch}.pkg.tar.zst", config["linux"]["arch"])
                self.assertEqual(values("1.2.3", arch)["ELF_MACHINE"], machine)
                self.assertEqual(config["macos"]["target"], "aarch64-apple-darwin")
        self.assertEqual(machine_arch("AMD64"), "x86_64")
        self.assertEqual(machine_arch("ARM64"), "aarch64")
        with self.assertRaises(ValueError):
            machine_arch("i686")
