#!/usr/bin/env python3
"""extension/shortcutBridge.js accelId and holdPlan: tests/installer/ext/shortcut-holds.mjs runs them under Node in the
fake GNOME Shell world (world.mjs), as the extension text tests do.

WinPoint's Windows shortcuts (Win+A, Win+S, Win+1…9, Win+Tab and the others) take their accelerators from GNOME's
keybindings while they have them, and give the user's values back afterwards (held-restore).
"""
from __future__ import annotations
import os
from pathlib import Path
import shutil
import subprocess
import unittest

HERE = Path(__file__).resolve().parent
NODE = os.environ.get("NODE") or shutil.which("node") or "/home/robin/.local/node/bin/node"


class ShortcutHolds(unittest.TestCase):
    def test_accelerators_are_taken_and_given_back_one_by_one(self):
        proc = subprocess.run([NODE, "--import", "./register.mjs", "shortcut-holds.mjs"], cwd=HERE/"ext",
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("shortcut-holds: ok", proc.stdout)


if __name__ == "__main__":
    unittest.main()
