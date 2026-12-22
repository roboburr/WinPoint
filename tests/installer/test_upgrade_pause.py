#!/usr/bin/env python3
"""A paused legacy desktop stays reversible and only its exact programs are stopped."""

import argparse
import ast
from contextlib import contextmanager
import io
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch, call, Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"scripts"))
import upgrade_pause as pause


SHELL = pause.Process(42, "win11-shell", "/home/test/.local/bin/win11-shell", 500)
PANEL = pause.Process(43, "win11-panel", "/home/test/.local/bin/win11-panel", 501)
EXPLORER = pause.Process(44, "win11-gtk-explorer", "/home/test/.local/bin/win11-gtk-explorer", 502)
GNOME = pause.Inspection("pause", (PANEL.name, SHELL.name), session="gnome")
HYPR = GNOME._replace(session="hyprland")


class InspectionTest(unittest.TestCase):
    @patch.object(pause, "_processes", return_value=[])
    def test_no_old_programs_has_no_session_dependency(self, active):
        self.assertEqual(pause.inspect(), pause.Inspection("none", ()))

    @patch.object(pause, "_processes", return_value=[SHELL, EXPLORER])
    @patch.object(pause, "_legacy_owned", return_value=True)
    def test_user_app_blocks_pause(self, owned, active):
        result = pause.inspect()
        self.assertEqual(result.state, "blocked")
        self.assertEqual(result.reason, "apps")
        self.assertIn("File Explorer", pause.blocked_message(result, "en"))
        self.assertIn("Verkenner", pause.blocked_message(result, "nl"))

    @patch.object(pause, "_processes", return_value=[SHELL])
    @patch.object(pause, "_legacy_owned", return_value=False)
    def test_unowned_process_blocks_without_signalling(self, owned, active):
        self.assertEqual(pause.inspect().reason, "ownership")

    @patch.object(pause, "_processes", return_value=[SHELL])
    @patch.object(pause, "_legacy_owned", return_value=True)
    @patch.object(pause, "_session", return_value="gnome")
    @patch.object(pause, "_same_session", return_value=False)
    def test_another_graphical_session_is_blocked(self, same, session, owned, active):
        self.assertEqual(pause.inspect().reason, "session")

    @patch.object(pause, "_processes", return_value=[PANEL, SHELL])
    @patch.object(pause, "_legacy_owned", return_value=True)
    @patch.object(pause, "_session", return_value="gnome")
    @patch.object(pause, "_same_session", return_value=True)
    @patch.object(pause, "_gnome_extension_owned", return_value=True)
    def test_pause_only_old_active_owned_shell(self, extension, same, session, owned, active):
        self.assertEqual(pause.inspect(), GNOME)
        extension.return_value = False
        self.assertEqual(pause.inspect().reason, "session")

    def test_locale_auto(self):
        with patch.dict(os.environ, {"LANG":"nl_NL.UTF-8", "WIN11_LANG":"auto", "LC_ALL":"", "LC_MESSAGES":""}):
            self.assertEqual(pause._language("auto"), "nl")


class ProcessTest(unittest.TestCase):
    def test_process_identity_matches_path_and_start_time_not_basename(self):
        with tempfile.TemporaryDirectory() as folder:
            proc = Path(folder)
            pid = proc/"42"
            pid.mkdir()
            (pid/"exe").symlink_to(SHELL.exe + " (deleted)")
            (pid/"stat").write_text("42 (old (shell)) " + " ".join(["S"] + ["0"]*18 + ["500"]))
            with patch.object(pause, "PROC", proc):
                paths = {SHELL.exe:SHELL.name}
                self.assertEqual(pause._read_process(42, paths), SHELL)
                self.assertIsNone(pause._read_process(42, {"/another/bin/win11-shell":SHELL.name}))

    @patch.object(pause.os, "pidfd_open", return_value=7)
    @patch.object(pause.os, "close")
    @patch.object(pause.signal, "pidfd_send_signal")
    @patch.object(pause, "_same_session", return_value=True)
    @patch.object(pause, "_read_process")
    def test_pid_reuse_must_not_signal(self, identity, same, signal_process, close, pidfd):
        identity.return_value = SHELL._replace(start=999)
        pause._signal_process(SHELL, Path("/home/test/.local"), "gnome")
        signal_process.assert_not_called()
        identity.return_value = SHELL
        pause._signal_process(SHELL, Path("/home/test/.local"), "gnome")
        signal_process.assert_called_once_with(7, signal.SIGTERM)
        self.assertEqual(close.call_count, 2)

    @patch.object(pause, "_processes", side_effect=[[SHELL, PANEL], []])
    @patch.object(pause, "_same_session", return_value=True)
    @patch.object(pause, "_signal_process")
    @patch.object(pause.time, "sleep")
    def test_gracefully_stops_only_shell_and_panel(self, sleep, send, same, processes):
        prefix = Path("/home/test/.local")
        pause._stop_shell(prefix, "gnome", "en")
        self.assertEqual(send.call_args_list, [call(SHELL,prefix,"gnome"),call(PANEL,prefix,"gnome")])

    @patch.object(pause, "_processes", return_value=[EXPLORER])
    @patch.object(pause, "_signal_process")
    def test_new_app_interrupts_pause_without_signalling_it(self, send, processes):
        with self.assertRaises(pause.PauseError):
            pause._stop_shell(Path("/home/test/.local"), "gnome", "en")
        send.assert_not_called()


class PauseTest(unittest.TestCase):
    def setUp(self):
        self.inspect = patch.object(pause, "inspect", return_value=GNOME).start()
        self.disable = patch.object(pause,"_disable_gnome").start()
        self.stop = patch.object(pause,"_stop_shell").start()
        self.restore = patch.object(pause,"_restore_gnome").start()
        self.original = {"enabled-extensions":["custom@abc"], "disabled-extensions":["dock@abc"]}
        patch.object(pause,"_gnome_list",side_effect=self.original.__getitem__).start()
        self.addCleanup(patch.stopall)

    def test_consent_required_before_changes(self):
        with self.assertRaises(pause.PauseError):
            with pause.paused(False,"en"):
                self.fail("No consent means no installer")
        self.disable.assert_not_called()
        self.stop.assert_not_called()
        self.restore.assert_not_called()

    def test_failure_after_pause_restores_gnome(self):
        with self.assertRaises(ValueError):
            with pause.paused(True,"en"):
                self.disable.assert_called_once()
                raise ValueError("Build failed")
        self.restore.assert_called_once_with(self.original)

    def test_gui_cancel_restores_gnome(self):
        with self.assertRaises(KeyboardInterrupt):
            with pause.paused(True,"en"):
                raise KeyboardInterrupt()
        self.restore.assert_called_once_with(self.original)

    def test_cancel_during_pause_restores_gnome(self):
        self.stop.side_effect = KeyboardInterrupt()
        with self.assertRaises(KeyboardInterrupt):
            with pause.paused(True,"en"):
                self.fail("Interrupted before installation")
        self.restore.assert_called_once_with(self.original)

    def test_pause_failure_restores_gnome(self):
        self.disable.side_effect = OSError("Extension failed to stop")
        with self.assertRaises(pause.PauseError):
            with pause.paused(True,"en"):
                self.fail("Failed before installation")
        self.restore.assert_called_once_with(self.original)

    def test_successful_migration_never_restores_old_uuid(self):
        with pause.paused(True,"en") as guard:
            guard.commit()
        self.restore.assert_not_called()

    def test_normal_install_never_changes_session(self):
        self.inspect.return_value = pause.Inspection("none", ())
        with pause.paused(False,"en") as guard:
            guard.commit()
        self.disable.assert_not_called()
        self.restore.assert_not_called()


class RestoreTest(unittest.TestCase):
    def test_uuid_only_membership_restoration_preserves_other_changes(self):
        previous = {"enabled-extensions":["user@abc",pause.OLD_UUID],"disabled-extensions":["dock@abc"]}
        current = {"enabled-extensions":["user@abc","new@abc"],"disabled-extensions":[pause.OLD_UUID,"dock@abc","second@abc"]}
        def run(*argv):
            if argv[0].endswith("gsettings"):
                current[argv[-2]] = ast.literal_eval(argv[-1])
            return Mock(stdout="Enabled: Yes\nState: ACTIVE\n")
        with patch.object(pause,"_gnome_list",side_effect=current.__getitem__), patch.object(pause,"_run",side_effect=run):
            pause._restore_gnome(previous)
        self.assertEqual(current, {"enabled-extensions":["user@abc",pause.OLD_UUID,"new@abc"],"disabled-extensions":["dock@abc","second@abc"]})

    def test_confirm_restarted_exact_shell_when_extension_cli_is_unavailable(self):
        previous = {"enabled-extensions":["user@abc"], "disabled-extensions":[]}
        with patch.object(pause,"_gnome_list",side_effect=previous.__getitem__), \
             patch.object(pause,"_run",side_effect=subprocess.CalledProcessError(2,["gnome-extensions"])), \
             patch.object(pause,"_processes",return_value=[PANEL,SHELL]), \
             patch.object(pause,"_legacy_owned",return_value=True), \
             patch.object(pause,"_same_session",return_value=True):
            pause._restore_gnome(previous)

    def test_marker_restore_keeps_exact_content_and_mode(self):
        with tempfile.TemporaryDirectory() as folder:
            marker=Path(folder)/"session"
            marker.write_bytes(b"abc\n")
            marker.chmod(0o640)
            original=pause._snapshot_marker(marker)
            marker.unlink()
            pause._restore_marker(marker,original)
            self.assertEqual(pause._snapshot_marker(marker),original)

    def test_hyprland_uses_original_cleanup_without_legacy_kill_loop(self):
        with tempfile.TemporaryDirectory() as folder:
            f=Path(folder)/"winpoint-hyprland"
            f.write_text("#!/bin/sh\nfind_pids() {\n    echo 42\n}\nis_running() {\n return 0\n}\n")
            with patch.object(pause.subprocess,"run") as execute:
                pause._run_hypr_off(f)
            code=execute.call_args.kwargs["input"]
            self.assertNotIn("echo 42",code)
            self.assertIn("find_pids() { return 0; }",code)
            self.assertEqual(execute.call_args.args[0], ["/bin/sh","-s","--","--off"])

    def test_hyprland_failure_restarts_prior_shell_and_restores_marker(self):
        with tempfile.TemporaryDirectory() as folder:
            config=Path(folder)
            marker=config/"winpoint/session"
            marker.parent.mkdir()
            marker.write_bytes(b"")
            with patch.object(pause,"inspect",return_value=HYPR), patch.object(pause,"_config",return_value=config), \
                 patch.object(pause,"_prefix",return_value=config), patch.object(pause,"_legacy_owned",return_value=True), \
                 patch.object(pause,"_hypr_launcher",return_value=config/"winpoint-hyprland"), \
                 patch.object(pause,"_stop_shell"), patch.object(pause,"_processes",return_value=[]), \
                 patch.object(pause,"_run_hypr_off",side_effect=lambda f:marker.unlink()), patch.object(pause,"_run") as run:
                with pause.paused(True,"en"):
                    self.assertFalse(marker.exists())
                self.assertTrue(marker.exists())
                run.assert_called_once_with(str(config/"winpoint-hyprland"),"--on")

    def test_hyprland_success_keeps_marker_but_does_not_restart(self):
        with tempfile.TemporaryDirectory() as folder:
            config=Path(folder)
            marker=config/"winpoint/session"
            marker.parent.mkdir()
            marker.write_bytes(b"hi")
            with patch.object(pause,"inspect",return_value=HYPR), patch.object(pause,"_config",return_value=config), \
                 patch.object(pause,"_prefix",return_value=config), patch.object(pause,"_hypr_launcher",return_value=config/"winpoint-hyprland"), \
                 patch.object(pause,"_stop_shell"), patch.object(pause,"_processes",return_value=[]), \
                 patch.object(pause,"_run_hypr_off",side_effect=lambda f:marker.unlink()), patch.object(pause,"_run") as run:
                with pause.paused(True,"en") as guard:
                    guard.commit()
                self.assertEqual(marker.read_bytes(),b"hi")
                run.assert_not_called()


class TerminalTest(unittest.TestCase):
    def test_non_interactive_requires_consent_before_install(self):
        with patch.object(pause,"inspect",return_value=GNOME), patch.object(pause.sys.stdin,"isatty",return_value=False), \
             patch.object(pause.subprocess,"Popen") as launch:
            with self.assertRaises(pause.PauseError):
                pause.run_installer(["installer"],"en")
            launch.assert_not_called()

    def test_old_graphical_wrapper_cannot_answer_pause_prompt(self):
        with patch.dict(os.environ,{"WINPOINT_SETUP_GUI":"1","WINPOINT_LEGACY_PAUSE_SUPERVISED":""}), \
             patch.object(pause,"inspect",return_value=GNOME), patch.object(pause.sys.stdin,"isatty",return_value=True), \
             patch("builtins.input") as ask, patch.object(pause.subprocess,"Popen") as launch:
            with self.assertRaisesRegex(pause.PauseError,"Download the latest WinPoint Setup.*Pause WinPoint and install"):
                pause.run_installer(["installer"],"en")
        ask.assert_not_called()
        launch.assert_not_called()

    def test_older_graphical_wrapper_retains_its_cancellation_marker(self):
        with tempfile.TemporaryDirectory() as folder:
            original=Path(folder)/"old-gui-cancel"
            child=Mock();child.wait.return_value=0
            with patch.dict(os.environ,{"WINPOINT_SETUP_GUI":"1","WINPOINT_SETUP_CANCEL_FILE":str(original)}), \
                 patch.object(pause,"inspect",return_value=pause.Inspection("none",())), \
                 patch.object(pause.subprocess,"Popen",return_value=child) as launch:
                self.assertEqual(pause.run_installer(["installer"],"en"),0)
            self.assertEqual(launch.call_args.kwargs["env"]["WINPOINT_SETUP_CANCEL_FILE"],str(original))
            self.assertFalse(original.exists())

    def test_successful_child_sets_supervised_environment(self):
        guard=pause.Pause()
        @contextmanager
        def fake_paused(approved, lang):
            self.assertTrue(approved)
            yield guard
        child=Mock();child.wait.return_value=0
        with patch.object(pause,"inspect",return_value=GNOME), patch.object(pause.sys.stdin,"isatty",return_value=True), \
             patch("builtins.input",return_value="yes"), patch.object(pause,"paused",fake_paused), \
             patch.object(pause.subprocess,"Popen",return_value=child) as launch:
            self.assertEqual(pause.run_installer(["installer"],"en"),0)
        self.assertTrue(guard.committed)
        self.assertEqual(launch.call_args.kwargs["env"]["WINPOINT_LEGACY_PAUSE_SUPERVISED"],"1")


if __name__ == "__main__":
    unittest.main()
