"""Run the actual system/session shell commands only as a user in a temporary root."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[2] / "scripts"
SESSION = runpy.run_path(str(SCRIPTS / "install-session.py"))
SYSTEM = runpy.run_path(str(SCRIPTS / "install-system.py"))
OLD = "usr/libexec/win11-gnome"
NAMES = ("release-upgrades-helper", "release-upgrade-attach")


@unittest.skipIf(os.geteuid() == 0, "The real installer ignores test roots as root")
class Migration(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        variables = patch.dict(os.environ, {"WIN11_SYSTEM_ROOT": str(self.root)})
        variables.start()
        self.addCleanup(variables.stop)
        self.old = self.root / OLD
        self.old.mkdir(parents=True)
        for name in NAMES:
            # The shipped .50 helpers differ from the new ones only in these paths.
            data = (SYSTEM["DATA"] / name).read_bytes().replace(b"winp-gnome", b"win11-gnome")
            for script in (SESSION, SYSTEM):
                self.assertIn(hashlib.sha256(data).hexdigest(), script["INSTALL_SCRIPT"])
            (self.old / name).write_bytes(data)

    def invoke(self, script, *, remove=False, session_only=False, valid=True):
        stage = Path(tempfile.mkdtemp(dir=self.root))
        sums = []
        if not remove:
            sums = (script["stage_files"](stage, not session_only) if script is SESSION
                    else script["stage_files"](stage))
            if not valid:
                sums[-1] = "0"*64
        # Discard the pkexec executable and invoke the shell ourselves.
        cmd = script["command"]("unused", stage, sums, remove)[1:]
        self.assertEqual(cmd[:2], ["/bin/sh", "-c"])
        result = subprocess.run(cmd, env={"WIN11_SYSTEM_ROOT": str(self.root)}, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0 if valid else 2, result.stdout+result.stderr)

    def test_existing_login_migrates_in_place(self):
        self.invoke(SESSION, session_only=True)
        mode = self.root / SESSION["MODES"].lstrip("/") / "winpoint.json"
        mode.write_text(mode.read_text().replace("winp-gnome@", "win11-gnome@"))
        self.assertTrue(SESSION["installed"](self.root))
        self.assertFalse(SESSION["compatible"](self.root))
        self.assertEqual(SESSION["stale"](self.root), ["winpoint.json"])
        self.assertEqual(SESSION["legacy_helpers"](self.root), [f"/{OLD}/{name}" for name in NAMES])
        self.invoke(SESSION, valid=False)
        self.assertFalse(SESSION["compatible"](self.root))
        self.assertTrue((self.old / NAMES[0]).exists())
        self.invoke(SESSION)
        self.assertTrue(SESSION["compatible"](self.root))
        self.assertEqual(json.loads(mode.read_text())["enabledExtensions"], ["winp-gnome@win11shell.local"])
        self.assertEqual(SESSION["stale"](self.root), [])
        self.assertEqual(SESSION["system_stale"](self.root), [])
        self.assertFalse(self.old.exists())

    def test_installed_helpers_still_retire_owned_duplicates(self):
        original = (self.old / NAMES[0]).read_bytes()
        (self.old / NAMES[1]).write_text("locally modified")
        self.invoke(SYSTEM)
        self.assertFalse((self.old / NAMES[0]).exists())
        self.assertEqual((self.old / NAMES[1]).read_text(), "locally modified")
        (self.old / NAMES[0]).write_bytes(original)
        self.assertEqual(SESSION["system_stale"](self.root), [NAMES[0]])
        self.invoke(SESSION, remove=True)
        self.assertEqual(list(self.old.iterdir()), [self.old / NAMES[1]])
        self.assertEqual(SESSION["removable"](self.root), [])

    def test_no_following_symlinks(self):
        moved = self.root / "other"
        self.old.rename(moved)
        self.old.symlink_to(moved)
        self.assertEqual(SESSION["legacy_helpers"](self.root), [])
        self.invoke(SESSION)
        self.assertEqual(len(list(moved.iterdir())), 2)
        self.old.unlink()
        self.old.mkdir()
        (self.old / NAMES[0]).symlink_to(moved / NAMES[0])
        self.invoke(SYSTEM, remove=True)
        self.assertTrue((self.old / NAMES[0]).is_symlink())
        self.assertEqual(len(list(moved.iterdir())), 2)


if __name__ == "__main__":
    unittest.main()
