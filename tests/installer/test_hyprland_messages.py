"""Run with python3 -I -B tests/installer/test_hyprland_messages.py on Linux with bubblewrap."""
import ast
from pathlib import Path
import shutil
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sandbox
from sandbox import G, RUN, Case
SCRIPTS = G/"scripts"
sys.path.insert(0, str(SCRIPTS))
import install


def uninstall_text(key, lang):
    # Importing uninstall.py would run the uninstaller.
    tree = ast.parse((SCRIPTS/"uninstall.py").read_text())
    pairs = next(n.value for n in tree.body if isinstance(n, ast.Assign)
                 and any(isinstance(t, ast.Name) and t.id == "T" for t in n.targets))
    return ast.literal_eval(pairs)[key][lang]


class HyprlandMessages(unittest.TestCase):
    """Run the release scripts and installed wrapper in a disposable, offline Hyprland session."""

    def test_terminal_cleanup_feedback(self):
        bundle = sandbox.fixture_root(RUN/"bundle-hypr-messages")
        (bundle/"bin").mkdir()
        for name in install.BINS:
            binary = bundle/"bin"/name
            binary.write_text("#!/bin/sh\nexit 97\n")
            binary.chmod(0o755)
        (bundle/"scripts").mkdir()
        for script in SCRIPTS.glob("*.py"):
            shutil.copy2(script, bundle/"scripts"/script.name)
        dest = bundle/"host/data/hyprland"
        dest.mkdir(parents=True)
        for f in (G/"host/data/hyprland").iterdir():
            if f.is_file():
                shutil.copy2(f, dest/f.name)
        for failure, lang in (("none", "en"), ("reload", "nl"), ("monitor", "en"), ("waybar", "nl"),
                              ("mako", "en"), ("unloaded", "nl"), ("active", "en")):
            with self.subTest(failure=failure):
                failed = failure not in ("none", "unloaded")
                case = Case("hypr-messages-" + failure)
                (case.data/"omarchy").mkdir()
                for tool in ("hyprctl", "waybar", "mako"):
                    stub = case.dir/"stubs"/tool
                    stub.write_text(
                        "#!/bin/sh\n"
                        'case "$*" in\n'
                        '  "-j monitors") echo \'[{"name":"DP-1"}]\'; exit 0 ;;\n'
                        '  "plugin unload "*) exit 97 ;;\n'
                        '  "-j plugin list") if test "$FAIL" = active; then echo \'[{"name":"winpoint-acrylic"}]\'; '
                        'else echo "[]"; fi; exit 0 ;;\n'
                        '  "eval return 1") echo ok; exit 0 ;;\n'
                        '  "eval hl.monitor"*) test "$FAIL" != monitor || exit 97 ;;\n'
                        '  reload) test "$FAIL" != reload || exit 97 ;;\n'
                        'esac\n'
                        'test "$FAIL" != "${0##*/}" || exit 97\n'
                        'echo ok\n')
                    stub.chmod(0o755)
                env = case.env(bundle/"bin", extra={"WIN11_NO_SESSION": None, "XDG_CURRENT_DESKTOP": "Hyprland",
                                                   "HYPRLAND_INSTANCE_SIGNATURE": "fixture", "FAIL": failure})
                proc = case.run(bundle/"scripts/install.py", bundle, ["--hyprland", "--lang", lang], env,
                                interpreter=["/usr/bin/python3", "-E", "-s", "-B"], tty=True)
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                self.assertNotIn("install-system.py", proc.stdout + proc.stderr)
                if failure in ("unloaded", "active"):
                    plugin = case.prefix/"lib/winpoint/winpoint-acrylic.so"
                    plugin.parent.mkdir(parents=True, exist_ok=True)
                    plugin.write_bytes(b"fixture")
                wrapper = case.prefix/"bin"/install.UNINSTALLER
                proc = case.run(wrapper, None, [], env, tty=True, interpreter=["/bin/sh"])
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                self.assertFalse(wrapper.exists())
                self.assertIn(uninstall_text("removed", lang), proc.stdout)
                self.assertEqual(uninstall_text("hyprRelogin", lang) in proc.stdout, failed, proc.stdout)
                for key in ("hyprReloaded", "omarchyRequested"):
                    self.assertEqual(uninstall_text(key, lang) in proc.stdout, not failed, proc.stdout)


if __name__ == "__main__":
    unittest.main()
