#!/usr/bin/env python3
"""Preserve the calendar flyout preference across the WinPoint path migration."""

import os
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch

import sandbox

SCRIPTS = sandbox.G / "scripts"
sys.path.insert(0, str(SCRIPTS))
import install


class CalendarStateMigration(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.state = Path(scratch.name)
        self.old = self.state / "win11-gnome/native-calendar-collapsed"
        self.new = self.state / "winp-gnome/native-calendar-collapsed"
        self.old.parent.mkdir()
        self.old.write_text("1")

    def test_move_preserves_file_and_unrelated_legacy_state(self):
        self.old.chmod(0o640)
        old_inode = self.old.stat().st_ino
        other = self.old.parent / "unrelated"
        other.write_text("keep")
        install.migrate_calendar_state(self.state)
        self.assertFalse(self.old.exists())
        self.assertEqual(self.new.read_text(), "1")
        self.assertEqual(self.new.stat().st_ino, old_inode)
        self.assertEqual(stat.S_IMODE(self.new.stat().st_mode), 0o640)
        self.assertEqual(other.read_text(), "keep")
        install.migrate_calendar_state(self.state)
        self.assertEqual(self.new.read_text(), "1")

    def test_existing_modern_state_wins_and_legacy_is_preserved(self):
        self.new.parent.mkdir()
        self.new.write_text("0")
        install.migrate_calendar_state(self.state)
        self.assertEqual(self.new.read_text(), "0")
        self.assertEqual(self.old.read_text(), "1")

    def test_recover_after_interruption_between_hardlink_and_unlink(self):
        self.new.parent.mkdir()
        os.link(self.old, self.new)
        install.migrate_calendar_state(self.state)
        self.assertFalse(self.old.parent.exists())
        self.assertEqual(self.new.read_text(), "1")

    def test_link_failure_leaves_old_file(self):
        with patch.object(install.os, "link", side_effect=PermissionError):
            install.migrate_calendar_state(self.state)
        self.assertEqual(self.old.read_text(), "1")
        self.assertFalse(self.new.exists())

    def test_symlink_source_or_destination_is_never_migrated(self):
        unrelated = self.state / "unrelated"
        unrelated.write_text("0")
        self.old.unlink()
        self.old.symlink_to(unrelated)
        install.migrate_calendar_state(self.state)
        self.assertTrue(self.old.is_symlink())
        self.assertFalse(self.new.exists())
        self.old.unlink()
        self.old.write_text("1")
        self.new.parent.mkdir(exist_ok=True)
        self.new.symlink_to(self.state / "missing")
        install.migrate_calendar_state(self.state)
        self.assertTrue(self.new.is_symlink())
        self.assertEqual(self.old.read_text(), "1")
        self.assertEqual(unrelated.read_text(), "0")

    def test_symlink_directory_is_not_used(self):
        unrelated = self.state / "unrelated"
        unrelated.mkdir()
        self.new.parent.symlink_to(unrelated)
        install.migrate_calendar_state(self.state)
        self.assertEqual(self.old.read_text(), "1")
        self.assertFalse((unrelated / self.old.name).exists())

    def test_xdg_state_home_must_be_absolute(self):
        with patch.object(Path, "home", return_value=self.state / "home"):
            for value in ("", "relative"):
                with patch.dict(os.environ, XDG_STATE_HOME=value):
                    self.assertEqual(install.state_home(), self.state / "home/.local/state")
            with patch.dict(os.environ, XDG_STATE_HOME=str(self.state)):
                self.assertEqual(install.state_home(), self.state)


class AlreadyMigratedInstall(unittest.TestCase):
    def test_repair_legacy_state_only_after_a_successful_install(self):
        with tempfile.TemporaryDirectory(prefix=".state-", dir=sandbox.G / "tests/installer") as work:
            with patch.object(sandbox, "RUN", Path(work)):
                c = sandbox.Case("repair")
                root = sandbox.fixture_root(c.dir / "source")
                build = sandbox.stub_build(c.dir / "build")
                state = c.dir / "custom-state"
                env = c.env(build, extra={"XDG_STATE_HOME": str(state)})
                script = SCRIPTS / "install.py"
                first = c.run(script, root, ["--lang", "en"], env)
                self.assertEqual(first.returncode, 0, first.stdout + first.stderr)
                old = state / "win11-gnome/native-calendar-collapsed"
                new = state / "winp-gnome/native-calendar-collapsed"
                old.parent.mkdir(parents=True)
                old.write_text("1")
                check = c.run(script, root, ["--check"], env)
                self.assertEqual(check.returncode, 0, check.stdout + check.stderr)
                self.assertEqual(old.read_text(), "1")
                self.assertFalse(new.exists())
                failed = c.run(script, root, ["--lang", "en"], dict(env, WIN11_INSTALL_TEST_FAIL="payload"))
                self.assertEqual(failed.returncode, 3, failed.stdout + failed.stderr)
                self.assertEqual(old.read_text(), "1")
                self.assertFalse(new.exists())
                repaired = c.run(script, root, ["--lang", "en"], env)
                self.assertEqual(repaired.returncode, 0, repaired.stdout + repaired.stderr)
                self.assertFalse(old.exists())
                self.assertEqual(new.read_text(), "1")


if __name__ == "__main__":
    unittest.main()
