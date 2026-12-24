#!/usr/bin/env python3
"""extension.js _suppressStartupOverview against a model of GNOME 50's startup: tests/installer/ext/startup-overview.mjs
runs it under Node in the fake GNOME Shell world (world.mjs), as the extension text tests do.

GNOME 50 never completes its startup when the overview is hidden while its startup animation runs, and the session
then takes no click or key at all (Ubuntu 26.04, 2026-12-24: start-in-overview is true under
XDG_CURRENT_DESKTOP=WinPoint:GNOME, and the extension loaded after GNOME had chosen the overview path).
"""
from __future__ import annotations
import os
from pathlib import Path
import shutil
import subprocess
import unittest

HERE = Path(__file__).resolve().parent
NODE = os.environ.get("NODE") or shutil.which("node") or "/home/robin/.local/node/bin/node"


class StartupOverview(unittest.TestCase):
    def test_overview_is_left_alone_until_startup_completes(self):
        proc = subprocess.run([NODE, "--import", "./register.mjs", "startup-overview.mjs"], cwd=HERE/"ext",
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("startup-overview: ok", proc.stdout)


if __name__ == "__main__":
    unittest.main()
