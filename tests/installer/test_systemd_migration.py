#!/usr/bin/env python3
"""Preserve user-created systemd drop-ins when WinPoint's unit prefix changes."""
from __future__ import annotations

import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import sandbox

SCRIPTS = sandbox.G / "scripts"
sys.path.insert(0, str(SCRIPTS))
import install

PREVIOUS = "68cd09503decd95cd9a549397822cdeb472ce11e"  # v0.9.50


def setUpModule():
    scratch = tempfile.TemporaryDirectory(prefix=".systemd-migration-", dir=sandbox.G / "tests/installer")
    unittest.addModuleCleanup(scratch.cleanup)
    unittest.addModuleCleanup(setattr, sandbox, "RUN", sandbox.RUN)
    sandbox.RUN = Path(scratch.name)


class SystemdDropins(unittest.TestCase):
    def setUp(self):
        self.c = sandbox.Case("dropins-" + self._testMethodName)
        self.root = sandbox.fixture_root(self.c.dir / "source")
        build = sandbox.stub_build(self.c.dir / "build")
        for name in install.OLD_BINS:
            path = build / name
            path.write_text("#!/bin/sh\nexit 97\n")
            path.chmod(0o755)
        self.env = self.c.env(build)
        self.units = self.c.config / "systemd/user"

    def install(self, *args, fail="", code=0):
        result = self.c.run(SCRIPTS / "install.py", self.root, list(args),
                            dict(self.env, WIN11_INSTALL_TEST_FAIL=fail))
        self.assertEqual(result.returncode, code, result.stdout + result.stderr)
        return result

    def install_previous(self):
        old = sandbox.old_scripts(self.c.dir / "previous/scripts", PREVIOUS, install.UNINSTALL_SCRIPTS)
        old_root = sandbox.fixture_root(old.parent / "source")
        for rel in ("extension/metadata.json", "extension/schemas/org.gnome.shell.extensions.win11-gnome.gschema.xml"):
            (old_root / rel).write_bytes(subprocess.check_output(["git", "-C", str(sandbox.G), "show", f"{PREVIOUS}:{rel}"]))
        (old_root / "extension/schemas/org.gnome.shell.extensions.winp-gnome.gschema.xml").unlink()
        result = self.c.run(old / "install.py", old_root, ["--lang", "en"], self.env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def create_dropin(self, name, content="[Service]\nCPUWeight=1000\n"):
        directory = self.units / name
        directory.mkdir(parents=True, mode=0o700)
        dropin = directory / "cpu-priority.conf"
        dropin.write_text(content)
        dropin.chmod(0o640)
        return dropin

    def test_move_from_legacy_preserves_settings_modes_and_stable_slice(self):
        self.install_previous()
        old = self.create_dropin("app-win11-panel-.service.d")
        task = self.create_dropin("app-win11-taskmgr-.service.d")
        portal = self.create_dropin("app-win11-file-portal.service.d")
        generic = self.create_dropin("app-win11-.service.d")
        stable = self.create_dropin("app-win11shell.slice.d")
        unrelated = self.create_dropin("app-win11-other-.service.d")
        files = (old, task, portal, generic)
        originals = {path: (path.stat(), path.parent.stat(), path.read_bytes()) for path in files}
        self.install("--check")
        self.assertTrue(all(path.is_file() for path in files))
        self.install("--lang", "en", fail="entries", code=3)
        self.assertTrue(all(path.is_file() for path in files))
        self.install("--lang", "en")
        for path, (file_info, directory_info, contents) in originals.items():
            new = path.parent.with_name(path.parent.name.replace("app-win11-", "app-winp-", 1)) / path.name
            self.assertFalse(path.exists())
            self.assertEqual(new.read_bytes(), contents)
            self.assertEqual((new.stat().st_mode, new.stat().st_uid, new.stat().st_ino),
                             (file_info.st_mode, file_info.st_uid, file_info.st_ino))
            self.assertEqual((new.parent.stat().st_mode, new.parent.stat().st_ino),
                             (directory_info.st_mode, directory_info.st_ino))
        self.assertTrue(stable.is_file())
        self.assertTrue(unrelated.is_file())

    def test_cleanup_after_an_earlier_rename_is_retryable(self):
        self.install()
        old = self.create_dropin("app-win11-panel-.service.d")
        new = self.units / "app-winp-panel-.service.d" / old.name
        self.install(fail="entries", code=3)
        self.assertTrue(old.is_file())
        self.assertFalse(new.exists())
        self.install("--lang", "en")
        self.assertFalse(old.exists())
        self.assertTrue(new.is_file())
        self.install("--lang", "en")
        self.assertTrue(new.is_file())

    def test_existing_targets_are_never_replaced_even_if_empty(self):
        self.install()
        old = self.create_dropin("app-win11-panel-.service.d")
        empty = self.units / "app-winp-panel-.service.d"
        empty.mkdir()
        old_task = self.create_dropin("app-win11-taskmgr-.service.d")
        new_task = self.create_dropin("app-winp-taskmgr-.service.d", "[Service]\nCPUWeight=50\n")
        self.install("--lang", "en")
        self.assertEqual(list(empty.iterdir()), [])
        self.assertIn("1000", old.read_text())
        self.assertIn("1000", old_task.read_text())
        self.assertIn("50", new_task.read_text())
        empty.rmdir()
        self.install("--lang", "en")
        self.assertFalse(old.exists())
        self.assertIn("1000", (empty / old.name).read_text())
        self.assertIn("1000", old_task.read_text())

    def test_linked_source_or_child_is_left_intact(self):
        self.install()
        source = self.create_dropin("app-win11-taskmgr-.service.d")
        linked = self.units / "app-win11-panel-.service.d"
        linked.symlink_to(source.parent, target_is_directory=True)
        (source.parent / "link.conf").symlink_to(source)
        self.install("--lang", "en")
        self.assertTrue(linked.is_symlink())
        self.assertTrue((source.parent / "link.conf").is_symlink())
        self.assertTrue(source.is_file())
        self.assertFalse((self.units / "app-winp-panel-.service.d").exists())
        self.assertFalse((self.units / "app-winp-taskmgr-.service.d").exists())

    def test_reload_only_after_a_move_and_only_with_running_manager(self):
        old = self.create_dropin("app-win11-panel-.service.d")
        self.create_dropin("app-win11-taskmgr-.service.d")
        # A socket path is limited to 108 bytes: keep it short even with a long $TMPDIR.
        scratch = tempfile.TemporaryDirectory(prefix="wp-", dir="/tmp" if os.path.isdir("/tmp") else None)
        self.addCleanup(scratch.cleanup)
        runtime = Path(scratch.name)
        (runtime / "systemd").mkdir()
        with patch.dict(os.environ, {"XDG_RUNTIME_DIR": str(runtime)}), \
             patch.object(install.subprocess, "run") as run, socket.socket(socket.AF_UNIX) as manager:
            # Install without a manager and with the old prefix still present.
            install.migrate_systemd_dropins(self.c.config, self.c.dir / "cache")
            self.assertFalse(old.exists())
            run.assert_not_called()
            manager.bind(str(runtime / "systemd/private"))
            install.migrate_systemd_dropins(self.c.config, self.c.dir / "cache")
            run.assert_not_called()
            self.create_dropin("app-win11-explorer-.service.d")
            self.create_dropin("app-win11-disks-.service.d")
            install.migrate_systemd_dropins(self.c.config, self.c.dir / "cache")
            run.assert_called_once()
            self.assertEqual(run.call_args.args[0], ["systemctl", "--user", "daemon-reload"])


if __name__ == "__main__":
    unittest.main()
