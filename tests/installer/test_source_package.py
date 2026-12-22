#!/usr/bin/env python3
"""Offline source distribution contract. No compilation, network, or live installation."""

import importlib.util
import json
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("release", ROOT/"tools/release.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

VERSION = "9.2.1"
COMMIT = "4f"*20
TOP = "winpoint-" + VERSION


class SourcePackage(unittest.TestCase):
    def test_publication_requires_exactly_the_source_pair_and_install_script_pair(self):
        expected = [TOP+"-source.tar.gz", TOP+"-source.tar.gz.sha256",
                    "WinPoint-Installer.sh", "WinPoint-Installer.sh.sha256"]
        self.assertEqual(release.asset_names(VERSION), expected)
        for assets in (expected[:2], expected + ["extra"],
                       [TOP+"-linux-x86_64.tar.gz", *expected[1:]], [*expected[:2], "setup.AppImage", "sha"]):
            with self.subTest(assets=assets), self.assertRaises(SystemExit):
                release.publish_commands(VERSION, COMMIT, "notes", assets, ["a"*64]*len(assets))

    def test_reject_old_build_directory_arguments_and_plugin_environment(self):
        with mock.patch("sys.stderr"), self.assertRaises(SystemExit) as exc:
            release.main(["build", VERSION, "--build-dir", "bin"])
        self.assertEqual(exc.exception.code, 2)
        with mock.patch.dict(os.environ, {"WINPOINT_HYPR_PLUGIN_DIR": "/old/plugins"}), \
                self.assertRaisesRegex(SystemExit, "WINPOINT_HYPR_PLUGIN_DIR"):
            release.package_commit(VERSION, COMMIT, Path("dist"))

    def test_no_prebuilt_contents_even_in_a_tracked_tree(self):
        for name, prefix in (
            ("bin/win11-shell", b"script"),
            ("host/data/hyprland/prebuilt/metadata.json", b"{}"),
            ("host/data/hyprland/winpoint-acrylic.so", b"anything"),
            ("native/target/release/win11-shell", b""),
            ("tools/appimage-installer/setup", b"\x7fELF\x02\x01"),
            ("extension/schemas/gschemas.compiled", b""),
            ("tools/old.AppImage", b""),
            ("vendor/libfoo.a", b"!<arch>\n"),
        ):
            with self.subTest(name=name), self.assertRaises(SystemExit):
                release.validate_member(Path(name), prefix)
        release.validate_member(Path("host/src/bin/panel.rs"), b"fn main(")

    def test_archive_has_one_root_exact_provenance_and_reproducible_metadata(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)
            archives = []
            for n in range(2):
                parent = path/str(n)
                tree = parent/TOP
                (tree/"scripts").mkdir(parents=True)
                installer = tree/"scripts/install.sh"
                installer.write_text("#!/bin/sh\n")
                installer.chmod(0o755)
                os.utime(installer, (n, n))
                (tree/"link").symlink_to("./scripts/install.sh")
                archive = parent/(TOP+"-source.tar.gz")
                release.write_archive(tree, archive, VERSION, COMMIT, 123456789)
                archives.append(archive)
                with tarfile.open(archive, "r:gz") as packed:
                    self.assertEqual(json.load(packed.extractfile(TOP+"/SOURCE.json")),
                                     {"version": VERSION, "commit": COMMIT})
                    self.assertTrue(packed.getmember(TOP+"/scripts/install.sh").mode & 0o111)
                    self.assertEqual(packed.getmember(TOP+"/link").linkname, "./scripts/install.sh")
                    self.assertEqual({m.mtime for m in packed}, {123456789})
                    self.assertEqual({Path(m.name).parts[0] for m in packed}, {TOP})
            self.assertEqual(archives[0].read_bytes(), archives[1].read_bytes())


if __name__ == "__main__":
    unittest.main()
