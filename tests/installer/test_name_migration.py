#!/usr/bin/env python3
"""Exercise the path transition from the last binary distribution, entirely in sandbox.Case."""
from __future__ import annotations

import fcntl
import json
import os
from pathlib import Path
import runpy
import signal
import subprocess
import sys
import tempfile
import time
import unittest

import sandbox

SCRIPTS = sandbox.G / "scripts"
sys.path.insert(0, str(SCRIPTS))
import install
import file_portal

PREVIOUS = "68cd09503decd95cd9a549397822cdeb472ce11e"  # v0.9.50
BUILD = runpy.run_path(str(SCRIPTS / "build-source.py"))


def setUpModule():
    # Keep these snapshots independent of the large regression suite's run directory.
    scratch = tempfile.TemporaryDirectory(prefix=".migration-", dir=sandbox.G / "tests/installer")
    unittest.addModuleCleanup(scratch.cleanup)
    unittest.addModuleCleanup(setattr, sandbox, "RUN", sandbox.RUN)
    sandbox.RUN = Path(scratch.name)


def snapshot(*folders):
    """Distinguish a missing file from an empty file and links from their targets."""
    return {path: ("link", os.readlink(path)) if path.is_symlink() else ("file", path.read_bytes())
            for folder in folders for path in folder.rglob("*") if path.is_symlink() or path.is_file()}


class InstalledNames(unittest.TestCase):
    def setUp(self):
        c = self.c = sandbox.Case("rename-" + self._testMethodName)
        self.root = sandbox.fixture_root(c.dir / "source")
        build = sandbox.stub_build(c.dir / "build")
        for name in install.OLD_BINS:
            path = build / name
            path.write_text("#!/bin/sh\nexit 97\n")
            path.chmod(0o755)
        self.env = c.env(build)
        self.legacy = c.prefix / "share/win11-gnome"
        self.payload = c.prefix / "share/winp-gnome"
        self.extensions = c.data / "gnome-shell/extensions"
        self.unit = c.config / "systemd/user"
        self.alias = c.data / "icons/Win11Shell"
        self.selector = c.config / "xdg-desktop-portal/gnome-portals.conf"
        self.selector.parent.mkdir()
        self.original = b"[preferred]\ndefault=gnome;gtk;\n# personal choice\n"
        self.selector.write_bytes(self.original)
        old = sandbox.old_scripts(c.dir / "previous/scripts", PREVIOUS, install.UNINSTALL_SCRIPTS)
        old_root = sandbox.fixture_root(old.parent / "source")
        for rel in ("extension/metadata.json", "extension/schemas/org.gnome.shell.extensions.win11-gnome.gschema.xml"):
            (old_root / rel).write_bytes(subprocess.check_output(
                ["git", "-C", str(sandbox.G), "show", f"{PREVIOUS}:{rel}"]))
        (old_root / "extension/schemas/org.gnome.shell.extensions.winp-gnome.gschema.xml").unlink()
        result = c.run(old / "install.py", old_root, ["--lang", "nl"], self.env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.legacy / install.MARKER).is_file())
        self.assertTrue((self.unit / file_portal.OLD_UNIT).is_file())
        self.assertTrue((self.extensions / install.OLD_UUID).is_dir())
        self.assertTrue(self.alias.samefile(self.legacy / "icons/Win11"))
        (c.config / "win11-gnome/pins.json").write_text('["pinned"]')
        self.settings = (c.config / "win11-gnome/settings.json").read_bytes()
        self.calendar = c.data / "win11-gnome-calendar"
        self.calendar.mkdir()
        (self.calendar / "events.json").write_text('["appointment"]')
        self.collapsed = c.dir / "home/.local/state/win11-gnome/native-calendar-collapsed"
        self.collapsed.parent.mkdir(parents=True)
        self.collapsed.write_text("1")
        self.job = c.dir / "cache/win11-gnome/winpoint/job.json"
        self.job.parent.mkdir(parents=True)
        self.job.write_text('{"job":"running"}')

    def install(self, *args, fail="", code=0):
        result = self.c.run(SCRIPTS / "install.py", self.root, list(args),
                            dict(self.env, WIN11_INSTALL_TEST_FAIL=fail))
        self.assertEqual(result.returncode, code, result.stdout + result.stderr)
        return result

    def personal_files(self):
        self.assertEqual((self.c.config / "winp-gnome/settings.json").read_bytes(), self.settings)
        self.assertEqual((self.c.config / "winp-gnome/pins.json").read_text(), '["pinned"]')
        self.assertEqual((self.c.data / "winp-gnome-calendar/events.json").read_text(), '["appointment"]')

    def test_move_reinstall_and_uninstall(self):
        c = self.c
        before = snapshot(c.config, c.data, c.prefix)
        report = json.loads(self.install("--check").stdout)
        self.assertTrue(report["ok"] and report["extensionChanged"])
        self.assertEqual(before, snapshot(c.config, c.data, c.prefix))
        self.install("--lang", "en")
        self.personal_files()
        self.assertFalse((c.config / "win11-gnome").exists())
        self.assertFalse(self.calendar.exists())
        self.assertFalse(self.collapsed.exists())
        self.assertEqual((self.c.dir / "home/.local/state/winp-gnome/native-calendar-collapsed").read_text(), "1")
        self.assertFalse(self.legacy.exists())
        self.assertTrue(install.owned(self.payload))
        self.assertFalse((self.payload / install.MIGRATING).exists())
        self.assertEqual(self.job.read_text(), '{"job":"running"}')
        for path in install.OLD_BINS:
            self.assertFalse((c.prefix / "bin" / path).exists(), path)
        for path in install.BINS:
            self.assertTrue((c.prefix / "bin" / path).is_file(), path)
        self.assertFalse((self.extensions / install.OLD_UUID).exists())
        schema = self.extensions / install.UUID / "schemas/org.gnome.shell.extensions.winp-gnome.gschema.xml"
        self.assertIn('id="org.gnome.shell.extensions.win11-gnome"', schema.read_text())
        self.assertFalse((self.unit / file_portal.OLD_UNIT).exists())
        self.assertIn("winp-file-portal", (self.unit / file_portal.UNIT).read_text())
        self.assertTrue(self.alias.samefile(self.payload / "icons/Win11"))
        desktop = (c.data / "applications/io.github.win11shell.Calendar.desktop").read_text()
        self.assertIn("bin/winp-calendar", desktop)
        self.assertIn("x-scheme-handler/winp-calendar;", desktop)
        self.assertIn("x-scheme-handler/win11-calendar;", desktop)
        self.install()
        self.personal_files()
        result = c.run(c.prefix / "bin/winpoint-uninstall", None, ["--files-only"], self.env, interpreter=["/bin/sh"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.personal_files()
        self.assertFalse(self.payload.exists())
        self.assertFalse(self.alias.is_symlink())
        self.assertFalse((self.unit / file_portal.UNIT).exists())
        self.assertFalse((self.extensions / install.UUID).exists())
        self.assertEqual(self.selector.read_bytes(), self.original)

    def test_rollback(self):
        c = self.c
        before = snapshot(c.config, c.data, c.prefix)
        inodes = {name: (c.prefix / "bin" / name).stat().st_ino for name in install.OLD_BINS}
        for step in ("paths", "binary", "aliases", "portal", "extension", "entries", "migration"):
            with self.subTest(step=step):
                self.install(fail=step, code=3)
                after = snapshot(c.config, c.data, c.prefix)
                self.assertEqual([p for p in before.keys() | after.keys() if before.get(p) != after.get(p)], [])
                self.assertEqual(inodes, {name: (c.prefix / "bin" / name).stat().st_ino for name in install.OLD_BINS})
                self.assertFalse(self.payload.exists())
                self.assertTrue(install.owned(self.legacy))

    def test_stop_if_both_generations_have_data(self):
        c = self.c
        for path in (c.config / "winp-gnome", c.data / "winp-gnome-calendar", self.extensions / install.UUID):
            with self.subTest(path=path):
                path.mkdir()
                (path / "private").write_text("do not remove")
                before = snapshot(c.config, c.data, c.prefix)
                result = json.loads(self.install("--check", code=1).stdout)
                self.assertFalse(result["ok"])
                self.assertIn(str(path), json.dumps(result))
                self.assertEqual(before, snapshot(c.config, c.data, c.prefix))
                (path / "private").unlink()
                path.rmdir()

    def test_foreign_payload_or_symlink_never_retired(self):
        c = self.c
        panel = c.prefix / "bin/win11-panel"
        panel.unlink()
        panel.symlink_to(c.prefix / "bin/win11-shell")
        self.install("--check", code=1)
        self.assertTrue(panel.is_symlink())
        panel.unlink()
        (self.legacy / install.MARKER).write_text("unrelated\n")
        self.install("--check", code=1)
        self.assertEqual((self.legacy / install.MARKER).read_text(), "unrelated\n")

    def test_nested_calendar_in_custom_prefix(self):
        self.calendar.rename(self.legacy / "calendar")
        self.install()
        self.personal_files()

    def test_explicit_file_chooser_preference_survives_unit_rename(self):
        edited = self.selector.read_bytes().replace(b"FileChooser=win11shell", b"FileChooser=gtk")
        self.assertIn(b"FileChooser=gtk", edited)
        self.selector.write_bytes(edited)
        self.install()
        self.assertEqual(self.selector.read_bytes(), edited)
        result = self.c.run(self.c.prefix / "bin/winpoint-uninstall", None, ["--files-only"], self.env,
                            interpreter=["/bin/sh"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.selector.read_bytes(), edited)

    def test_interrupted_move_resumes_without_forking_settings(self):
        c = self.c
        step = "paths:wait"
        with c.start(SCRIPTS / "install.py", self.root, [], dict(self.env, WIN11_INSTALL_TEST_FAIL=step)) as proc:
            log = c.dir / "logs" / f"{c.runs:02d}-install.err"
            deadline = time.monotonic() + 15
            while step not in log.read_text() and proc.poll() is None and time.monotonic() < deadline:
                time.sleep(0.05)
            self.assertIn(step, log.read_text())
            os.kill(sandbox.descendant(proc.pid), signal.SIGKILL)
            proc.wait(timeout=10)
        self.assertTrue((self.payload / install.MIGRATING).is_file())
        self.personal_files()
        self.assertTrue(json.loads(self.install("--check").stdout)["ok"])
        self.install()
        self.personal_files()
        self.assertFalse((c.config / "win11-gnome").exists())
        self.assertFalse(self.calendar.exists())
        self.assertFalse(self.legacy.exists())
        self.assertFalse((self.payload / install.MIGRATING).exists())
        self.assertTrue(self.alias.samefile(self.payload / "icons/Win11"))

    def test_running_calendar_blocks_check_and_install(self):
        # Only the sandbox child runs the dummy calendar. Both the writer and the
        # installer see each other through the private PID namespace.
        c = self.c
        guard = c.dir / "active.sh"
        guard.write_text("""#!/bin/sh
set -eu
calendar="$WIN11_INSTALL_PREFIX/bin/win11-calendar"
cp /usr/bin/python3 "$calendar"
"$calendar" -c 'import time; time.sleep(30)' &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
sleep .05
for flag in --check ""; do
    status=0
    /usr/bin/python3 -B "$1" "$2" $flag || status=$?
    test "$status" = 1
    kill -0 "$pid"
done
""")
        result = c.run(guard, SCRIPTS / "install.py", [str(self.root)], self.env)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["code"], "legacyRunning")
        self.assertIn("win11-calendar", report["params"]["programs"])
        self.assertIn("winpoint-hyprland --off", result.stderr)
        self.assertTrue(self.calendar.is_dir())
        self.assertTrue(self.legacy.is_dir())
        self.assertFalse(self.payload.exists())


class SourceNames(unittest.TestCase):
    def test_fresh_install_publishes_only_the_new_names(self):
        c = sandbox.Case("fresh")
        root = sandbox.fixture_root(c.dir / "source")
        env = c.env(sandbox.stub_build(c.dir / "build"))
        result = c.run(SCRIPTS / "install.py", root, ["--lang", "en"], env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(install.owned(c.prefix / "share/winp-gnome"))
        self.assertTrue((c.config / "winp-gnome/settings.json").is_file())
        self.assertTrue((c.data / "gnome-shell/extensions" / install.UUID).is_dir())
        self.assertFalse((c.prefix / "share/win11-gnome").exists())
        self.assertFalse((c.config / "win11-gnome").exists())
        self.assertEqual({p.name for p in (c.prefix / "bin").iterdir()}, {*install.BINS, install.UNINSTALLER})

    def test_compatibility_alias_stays_in_build_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "target"
            (target / "release").mkdir(parents=True)
            machine = {"x86_64": 62, "aarch64": 183}[os.uname().machine]
            header = b"\x7fELF\x02\x01\x01".ljust(16, b"\0") + bytes((2, 0, machine, 0))
            ident = {"version": "0.9.50", "commit": "a" * 40}
            for name in install.BINS:
                path = target / "release" / name
                path.write_bytes(header.ljust(64, b"\0") + b"WinPoint 0.9.50\n")
                path.chmod(0o755)
            destination = Path(tmp) / "bin"
            for _ in range(2):
                BUILD["publish_binaries"](target, destination, ident)
                self.assertTrue((destination / "win11-panel").samefile(destination / "winp-panel"))
                metadata = json.loads((destination / install.LOCAL_BUILD_MARKER).read_bytes())
                self.assertEqual(set(metadata["sha256"]), set(install.BINS))
                self.assertNotIn("win11-panel", metadata["sha256"])
            link = destination / "win11-panel"
            link.unlink()
            link.write_text("foreign")
            with self.assertRaises(BUILD["BuildError"]):
                BUILD["publish_binaries"](target, destination, ident)
            self.assertEqual(link.read_text(), "foreign")

    def test_cache_move_honours_lock_and_keeps_old_job(self):
        with tempfile.TemporaryDirectory() as tmp:
            old = Path(tmp) / "win11-gnome/source-build"
            cache = Path(tmp) / "winp-gnome/source-build"
            cache.parent.mkdir()
            old.mkdir(parents=True)
            job = old.parent / "winpoint/job.json"
            job.parent.mkdir()
            job.write_text("active")
            (old / "object").write_text("warm")
            with (old / "build.lock").open("w") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                with self.assertRaises(BUILD["BuildError"]):
                    BUILD["reuse_legacy_cache"](cache)
                self.assertTrue((old / "object").exists())
            BUILD["reuse_legacy_cache"](cache)
            self.assertEqual((cache / "object").read_text(), "warm")
            self.assertEqual(job.read_text(), "active")
            self.assertFalse(old.exists())


if __name__ == "__main__":
    unittest.main()
