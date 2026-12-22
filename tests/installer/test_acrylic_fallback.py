"""Non-destructive checks. Exercise the installed Lua templates with a real interpreter."""
import contextlib
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/"scripts"))
import install

LUA = shutil.which("lua5.5") or shutil.which("lua5.4") or shutil.which("lua")
STUB = r"""
local cfg = os.getenv("HOME") .. "/.config/winpoint/"
local timers, commands, loads, active, blur, bars = {}, {}, 0, false, false, false
local function nop() end
local function exists(name)
  local f = io.open(cfg .. name, "r")
  if f then f:close() end
  return f ~= nil
end
local function defer(fn, opts)
  assert(opts.type == "oneshot" and opts.timeout >= 1000)
  timers[#timers+1] = fn
end
local function tick()
  local pending = timers
  timers = {}
  for _, fn in ipairs(pending) do fn() end
end
local dispatch = setmetatable({}, {__index = function() return nop end})
hl = setmetatable({
  timer = defer, dsp = {exec_cmd = nop, window = dispatch, focus = nop},
  get_loaded_plugins = function() return active and {{name="winpoint-acrylic"}} or {} end,
  plugin = {hyprbars = {}, load = function(path)
    assert(active or exists("acrylic-loading"), "guard must precede registration")
    loads = loads + 1
  end},
  config = function(values)
    if values.decoration and values.decoration.blur then blur = values.decoration.blur.enabled end
    if values.plugin and values.plugin.hyprbars then bars = not values.plugin.hyprbars.enabled end
  end,
  exec_cmd = function(command) commands[#commands+1] = command end
}, {__index = function() return nop end})
local function session()
  timers, bars = {}, false
  dofile(cfg .. "session.lua")
  assert(blur and bars == active, "keep native blur and the existing title bars on fallback")
end
local function gate(...)
  return assert(loadfile(cfg .. "acrylic.lua"))(...)
end
local function expect_recovery()
  assert(exists("acrylic-disabled") and not exists("acrylic-loading"))
  tick()
  assert(#commands == 1 and commands[1]:find("rebuild-acrylic.py", 1, true))
  assert(commands[1]:match(" --pid %d+$"))
end
"""


class AcrylicFallback(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory(prefix="winpoint 'test ")
        self.addCleanup(d.cleanup)
        home = self.home = Path(d.name)
        prefix = home/".local"
        self.cfg = home/".config/winpoint"
        self.plugin = prefix/"lib/winpoint/winpoint-acrylic.so"
        self.launcher = prefix/"bin/winpoint-hyprland"
        self.launcher.parent.mkdir(parents=True)
        self.plan = install.Plan(ROOT, None, prefix, home/"data", home/".config", home/"cache",
                                 prefix/"share/win11-gnome", hyprland=True)
        self.tx = install.Transaction(home)
        self.tx.begin()
        self.digest = hashlib.sha256(Path(LUA or sys.executable).read_bytes()).hexdigest()
        self.plan.hyprland_sha256 = self.digest
        with mock.patch.object(install, "hyprland_digest", return_value=self.digest), \
                mock.patch.object(install, "install_hyprland_plugin", side_effect=self.local_plugin(b"fixture")):
            install.write_hyprland(self.plan, self.tx)
        self.env = {"HOME": str(home), "PATH": "/usr/bin:/bin", "OMARCHY_PATH": str(home/"empty")}

    def local_plugin(self, filename_bytes):
        def compile_plugin(plan, tx):
            source = tx.dir/"compiled-acrylic.so"
            source.write_bytes(filename_bytes)
            source.chmod(0o755)
            tx.makedirs(self.plugin.parent)
            tx.binary(source, self.plugin)
            plan.acrylic_problem = None
        return compile_plugin

    def cli(self, option, **env):
        return subprocess.check_output([self.launcher, option], env={**self.env, **env}, text=True, timeout=5)

    def lua(self, code, session="current", verify=False):
        if not LUA:
            self.skipTest("Lua 5.4+ is required for Hyprland template tests")
        args = [LUA, "-"] + (["--verify-config"] if verify else [])
        run = subprocess.run(args, text=True, input=STUB + code, capture_output=True, timeout=5,
                             env=dict(self.env, HYPRLAND_INSTANCE_SIGNATURE=session))
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_registered_deferred_and_recursive_reload(self):
        self.lua("""
session()
assert(loads == 1 and exists("acrylic-loading"))
active = true
session()
assert(loads == 2 and exists("acrylic-loading"))
tick()
assert(not exists("acrylic-loading") and not exists("acrylic-disabled"))
session()
assert(loads == 3 and not exists("acrylic-loading"))
""")

    def test_interrupted_initialization_then_fresh_process(self):
        self.lua('session(); assert(loads == 1)')
        self.lua('session(); assert(loads == 0); expect_recovery()', session="next")
        self.assertIn("interrupted", self.cli("--acrylic-status"))
        self.lua('session(); assert(loads == 0)', session="another")

    def test_rejection_and_exception(self):
        for body in ('session(); tick()', 'hl.plugin.load = function() error("declined") end; session()',
                     'hl.get_loaded_plugins = function() error("unavailable") end; session()'):
            with self.subTest(body=body):
                self.cli("--retry-acrylic")
                self.lua(body + '; expect_recovery()')

    def test_tty_safe_mode_and_next_login_only(self):
        self.assertIn("--safe-mode", self.cli("--help"))
        self.cli("--safe-mode")
        self.assertIn("Manual safe mode", self.cli("--acrylic-status"))
        self.lua('session(); tick(); assert(loads == 0 and #commands == 0)')
        self.lua('active = true; session(); assert(loads == 1)')  # retain until logout
        self.cli("--retry-acrylic", HYPRLAND_INSTANCE_SIGNATURE="current")
        self.lua('session(); assert(loads == 0)')
        self.lua('session(); assert(loads == 1)', session="next")

    def test_live_load_is_guarded(self):
        self.lua("""
gate("live", "42")
assert(exists("acrylic-loading") and loads == 0)
active = true
gate("verify", "42")
tick()
assert(not exists("acrylic-loading") and loads == 0)
""")
        self.lua('gate("live", "91"); gate("verify", "91"); expect_recovery()')
        self.assertIn("rejected", self.cli("--acrylic-status"))

    def test_running_executable_and_plugin_are_both_checked(self):
        fp = self.cfg/"acrylic.sha256"
        original = fp.read_text()
        self.assertEqual(original, self.digest + " " + hashlib.sha256(b"fixture").hexdigest() + "\n")
        for text, reason in ((original.replace(self.digest, "b"*64), "Hyprland has changed"),
                             (self.digest + " " + "c"*64, "plugin is missing or has changed"),
                             ("unavailable build failure", "unavailable"), ("", "Missing Acrylic")):
            with self.subTest(reason=reason):
                self.cli("--retry-acrylic")
                fp.write_text(text)
                self.lua('session(); assert(loads == 0); expect_recovery()')
                self.assertIn(reason, self.cli("--acrylic-status"))

    def test_verify_config_and_no_session(self):
        self.lua('session(); assert(not exists("acrylic-loading"))', verify=True)
        self.lua('session(); assert(not exists("acrylic-loading"))', session="")

    def test_rollback_restores_previous_binary_pair(self):
        self.tx.commit()
        self.tx = install.Transaction(self.home)
        self.tx.begin()
        with mock.patch.object(install, "hyprland_digest", return_value="9"*64), \
                mock.patch.object(install, "install_hyprland_plugin", side_effect=self.local_plugin(b"different")), \
                contextlib.redirect_stderr(io.StringIO()):
            install.install_acrylic_pair(self.plan, self.tx)
        self.assertTrue((self.cfg/"acrylic.sha256").read_text().startswith("unavailable "))
        self.assertTrue(self.tx.rollback())
        self.assertEqual(self.plugin.read_bytes(), b"fixture")
        self.lua("session(); assert(loads == 1)")

    def test_initial_build_and_recovery_tools(self):
        for args in (["--hyprland"], ["--rebuild-acrylic", "--hyprland"]):
            with self.subTest(args=args), mock.patch.object(install, "locate", return_value=self.plan), \
                    mock.patch.object(install, "lock_share"), mock.patch.object(install, "prepare", return_value=self.plan), \
                    mock.patch.object(install, "root_step"), mock.patch.object(install, "hyprland_digest", return_value=self.digest), \
                    mock.patch.object(install, "install_arch_plugin_packages") as packages, \
                    mock.patch.object(install, "apply", return_value=0), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(install.main(ROOT, args), 0)
                packages.assert_called_once_with(self.plan)
        with mock.patch.object(install, "check", return_value=0), mock.patch.object(install, "locate") as locate:
            self.assertEqual(install.main(ROOT, ["--check", "--rebuild-acrylic"]), 0)
            locate.assert_not_called()

    def test_autostart_is_only_a_marker_and_checks_hook(self):
        marker = self.cfg/"session"
        main = self.cfg.parent/"hypr/hyprland.lua"
        main.parent.mkdir()
        main.write_text("-- original\n")
        for flag in ("--autostart-on", "--autostart-status"):
            run = subprocess.run([self.launcher, flag], env=self.env, capture_output=True)
            self.assertEqual(run.returncode, 1)
            self.assertIn(b"session switch", run.stderr)
        run = subprocess.run([self.launcher, "--session-on"], env={**self.env, "HYPRLAND_INSTANCE_SIGNATURE":"test"},
                             capture_output=True, timeout=5)
        self.assertEqual(run.returncode, 1)
        self.assertIn(b"session switch", run.stderr)
        self.assertFalse(marker.exists())
        main.write_text(install.SESSION_SWITCH + "-- original\n")
        for flag, expected in (("status", "off"), ("on", "on"), ("on", "on"), ("status", "on"),
                               ("off", "off"), ("off", "off"), ("status", "off")):
            self.assertEqual(self.cli("--autostart-"+flag), expected+"\n")
            self.assertEqual(marker.is_file(), expected == "on")
        self.assertEqual(main.read_text(), install.SESSION_SWITCH + "-- original\n")
        marker.symlink_to(main)
        run = subprocess.run([self.launcher, "--autostart-on"], env=self.env, capture_output=True)
        self.assertEqual(run.returncode, 1)
        self.assertIn(b"Invalid", run.stderr)
        self.assertEqual(main.read_text(), install.SESSION_SWITCH + "-- original\n")

    def test_desktop_shortcut_and_recovery_payload(self):
        self.plan.applications = self.plan.data/"applications"
        self.plan.entries = install.load_entries(ROOT)
        self.plan.language = "nl"
        install.write_entries(self.plan, self.tx)
        entry = self.plan.applications/install.HYPRLAND_STARTUP
        self.assertTrue(install.own_startup_entry(entry))
        text = entry.read_text()
        self.assertIn("Name=WinPoint opstarten", text)
        self.assertIn("--page startup", text)
        self.assertNotIn("NoDisplay=true", text)
        self.assertIn("Terminal=false", text)
        self.assertIn("StartupWMClass=io.github.win11shell.Settings", text)
        stage = self.home/"stage"
        stage.mkdir()
        with mock.patch.object(install.icon_bundle, "copy_into_payload"):
            install.stage_payload(self.plan, stage)
        self.assertIn("exec_cmd", (self.cfg/"acrylic.lua").read_text())
        self.assertNotIn("@REBUILD_COMMAND@", (self.cfg/"acrylic.lua").read_text())
        self.assertEqual((stage/"hyprland/rebuild-acrylic.py").read_bytes(),
                         (ROOT/"scripts/rebuild-acrylic.py").read_bytes())
        for item in (ROOT/"host/data/hyprland/acrylic-plugin").iterdir():
            if item.suffix in (".hpp", ".cpp") or item.name == "CMakeLists.txt":
                self.assertEqual((stage/"hyprland/acrylic-plugin"/item.name).read_bytes(), item.read_bytes())
        self.assertTrue(self.tx.rollback())
        self.assertFalse(entry.exists())

    def test_live_launcher_only_loads_its_own_ticket(self):
        if not LUA:
            self.skipTest("Lua 5.4+ is required for Hyprland template tests")
        # No access to a real compositor, shell or notification daemon.
        tools = self.home/"tools"
        tools.mkdir()
        for name in ("python3", "grep", "readlink"):
            (tools/name).symlink_to(shutil.which(name))
        (tools/"nohup").symlink_to("/usr/bin/true")
        (tools/"pkill").symlink_to("/usr/bin/true")
        (self.home/"stubs.lua").write_text(STUB)
        ctl = tools/"hyprctl"
        ctl.write_text("""#!/bin/sh
if [ "$1" = eval ]; then
    if [ "$2" != 'return 1' ]; then
        { /usr/bin/cat "$HOME/stubs.lua"; printf '%s\\n' "$2"; } | "$LUA" - || exit 1
    fi
    echo ok
elif [ "$1" = plugin ] && [ "$2" = load ]; then
    echo "$3" >> "$HOME/load"
fi
""")
        ctl.chmod(0o755)
        env = dict(PATH=str(tools), LUA=LUA, HYPRLAND_INSTANCE_SIGNATURE="fake")
        self.assertEqual(self.cli("--on", **env), "on\n")
        self.assertEqual((self.home/"load").read_text(), str(self.plugin)+"\n")
        self.assertIn("rejected", self.cli("--acrylic-status"))
        self.cli("--on", **env)
        self.assertEqual((self.home/"load").read_text(), str(self.plugin)+"\n")
        self.cli("--safe-mode")
        self.cli("--on", **env)
        self.assertEqual((self.home/"load").read_text(), str(self.plugin)+"\n")

    def test_gui_protocol_and_terminal_output(self):
        for gui in ("0", "1"):
            with mock.patch.dict(os.environ, WINPOINT_SETUP_GUI=gui), contextlib.redirect_stdout(io.StringIO()) as out, \
                    contextlib.redirect_stderr(io.StringIO()) as err:
                install.acrylic_message("start")
                install.acrylic_message("first\nsecond", warning=True)
                lines = (out.getvalue()+err.getvalue()).splitlines()
                self.assertEqual(lines, ["WINPOINT_NOTICE start", "WINPOINT_WARNING first second"] if gui == "1"
                                 else ["start", "first second"])


if __name__ == "__main__":
    unittest.main()
