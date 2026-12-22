"""Private, mocked compositor and compiler. Never calls system tools or posts a notification."""
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import patch


path = Path(__file__).resolve().parents[2] / "scripts/rebuild-acrylic.py"
spec = importlib.util.spec_from_file_location("acrylic_repair", path)
repair = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repair)
NEW = "a" * 64
OLD = "b" * 64
def fake_elf(machine):
    return b"\x7fELF\x02\x01" + bytes(10) + b"\x03\x00" + machine.to_bytes(2, "little") + bytes(90)


FAKE_ELF = fake_elf({"x86_64": 62, "aarch64": 183}[os.uname().machine])


class Recovery(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name) / "prefix with spaces"
        self.cfg = base / "config/winpoint"
        self.plugin = base / "lib/winpoint/winpoint-acrylic.so"
        self.payload = base / "share/win11-gnome"
        self.source = self.payload / "hyprland/acrylic-plugin"
        self.fp = self.cfg / "acrylic.sha256"
        self.block = self.cfg / "acrylic-disabled"
        self.safe = self.cfg / "acrylic-safe-mode"
        self.attempt = self.cfg / "acrylic-attempt"
        for directory in (self.cfg, self.plugin.parent, self.source):
            directory.mkdir(parents=True)
        (self.payload / "VERSION").write_text("0.9.48\n")
        (self.source / "CMakeLists.txt").touch()
        self.plugin.write_bytes(b"old")
        self.block.write_text("auto Hyprland has changed.\n")
        self.fp.write_text(OLD + " " + repair.digest(self.plugin) + "\n")
        self.pair = self.originals()
        self.notice = self.enterContext(patch.object(repair, "notify"))
        self.server = self.enterContext(patch.object(repair, "compositor", return_value=(NEW, NEW)))
        self.command = self.enterContext(patch.object(repair, "run", side_effect=self.tools))

    def tools(self, argv, *args, **kwargs):
        if argv[:2] == ["cmake", "--build"]:
            self.assertEqual(argv[-2:], ["--parallel", "1"])
            self.assertEqual(argv[2].stat().st_mode & 0o077, 0)
            (argv[2] / self.plugin.name).write_bytes(FAKE_ELF)
        if argv[0] == "nm":
            return "00 T pluginInit\n10 T pluginExit\n20 T pluginAPIVersion\n"
        if argv[0] == "ldd":
            return "libwayland-server.so.0 => /usr/lib/libwayland-server.so.0"

    def recover(self):
        return repair.recover(self.payload, self.cfg, self.plugin, 234, "instance-A")

    def originals(self):
        return self.plugin.read_bytes(), self.fp.read_bytes(), self.block.read_bytes()

    def test_verifies_native_machine_before_inspecting_plugin(self):
        for arch, native, foreign in (("x86_64", 62, 183), ("aarch64", 183, 62)):
            with self.subTest(arch=arch), patch.object(repair.os, "uname", return_value=SimpleNamespace(machine=arch)):
                self.plugin.write_bytes(fake_elf(native))
                self.assertEqual(repair.verify(self.plugin, io.StringIO()), repair.digest(self.plugin))
                self.command.reset_mock()
                self.plugin.write_bytes(fake_elf(foreign))
                with self.assertRaisesRegex(ValueError, f"native {arch}"):
                    repair.verify(self.plugin, io.StringIO())
                self.command.assert_not_called()

    def test_build_verifies_and_pairs_then_waits_for_new_session(self):
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.plugin.read_bytes(), FAKE_ELF)
        self.assertEqual(self.fp.read_text(), NEW + " " + hashlib.sha256(FAKE_ELF).hexdigest() + "\n")
        self.assertEqual(self.block.read_text(), "retry instance-A\n")
        self.assertEqual(self.attempt.read_text(), "0.9.48 " + NEW + "\nready\n")
        self.assertIn("Hyprland is gewijzigd", self.notice.call_args_list[0].args[0])
        self.assertIn("volgende aanmelding", self.notice.call_args.args[0])
        self.assertEqual([x.args[0][0] for x in self.command.call_args_list],
                         ["pkg-config", "cmake", "cmake", "nm", "ldd"])
        self.assertEqual(self.server.call_count, 2)
        self.block.write_text("auto load interrupted")
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.command.call_count, 5)
        self.assertEqual(self.notice.call_count, 3)

    def test_missing_tool_keeps_previous_artifacts_and_suppresses_retries(self):
        self.command.side_effect = FileNotFoundError("cmake")
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)
        self.assertIn("gewone blur", self.notice.call_args.args[0])
        self.assertIn("volgende WinPoint-update", self.notice.call_args.args[0])
        self.assertIn("cmake", (self.cfg / "acrylic-rebuild.log").read_text())
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.command.call_count, 1)
        self.command.side_effect = self.tools
        (self.payload / "VERSION").write_text("0.9.49")
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.plugin.read_bytes(), FAKE_ELF)

    def test_invalid_export_and_english_failure(self):
        settings = self.cfg.parent / "win11-gnome/settings.json"
        settings.parent.mkdir()
        settings.write_text('{"language":"en"}')
        self.command.side_effect = lambda argv, *a, **k: "" if argv[0] == "nm" else self.tools(argv)
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)
        self.assertIn("standard blur", self.notice.call_args.args[0])
        self.assertIn("next WinPoint update", self.notice.call_args.args[0])
        self.assertIn("Missing export pluginInit", (self.cfg / "acrylic-rebuild.log").read_text())

    def test_invalid_export_dutch_diagnostic(self):
        self.command.side_effect = lambda argv, *a, **k: "" if argv[0] == "nm" else self.tools(argv)
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)
        self.assertIn("De functie pluginInit ontbreekt", (self.cfg / "acrylic-rebuild.log").read_text())

    def test_fingerprint_rename_failure_rolls_back_binary(self):
        rename = os.replace
        def fail(src, dst):
            if dst == self.fp:
                raise OSError("no space")
            rename(src, dst)
        with patch.object(repair.os, "replace", side_effect=fail):
            self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)

    def test_final_marker_failure_rolls_back_both_files(self):
        rename = os.replace
        def fail(src, dst):
            if dst == self.block:
                raise OSError("permission change")
            rename(src, dst)
        with patch.object(repair.os, "replace", side_effect=fail):
            self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)
        self.assertTrue(self.attempt.read_text().endswith("failed\n"))

    def test_build_rejects_missing_library(self):
        self.command.side_effect = lambda argv, *a, **k: (
            "libxcb => not found" if argv[0] == "ldd" else self.tools(argv))
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)

    def test_foreign_linked_destination_is_never_replaced(self):
        target = self.plugin.with_name("another-object")
        self.plugin.rename(target)
        self.plugin.symlink_to(target)
        self.assertEqual(self.recover(), 1)
        self.assertTrue(self.plugin.is_symlink())
        self.assertEqual(self.originals(), self.pair)

    def test_manual_state_before_and_during_build_is_preserved(self):
        self.safe.write_text("manual")
        self.assertEqual(self.recover(), 0)
        self.command.assert_not_called()
        self.safe.unlink()
        def manual(argv, *args, **kwargs):
            if argv[0] == "ldd":
                self.safe.write_text("manual")
            return self.tools(argv)
        self.command.side_effect = manual
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.safe.read_text(), "manual")
        self.assertEqual(self.originals(), self.pair)

    def test_mismatch_then_matching_login(self):
        self.server.return_value = (OLD, NEW)
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.recover(), 0)
        self.notice.assert_called_once()
        self.command.assert_not_called()
        self.server.return_value = (NEW, NEW)
        self.assertEqual(self.recover(), 0)
        self.assertEqual(self.plugin.read_bytes(), FAKE_ELF)

    def test_update_during_build_keeps_original_pair(self):
        self.server.side_effect = [(NEW, NEW), (NEW, "c" * 64)]
        self.assertEqual(self.recover(), 1)
        self.assertEqual(self.originals(), self.pair)

    def test_parallel_recovery_never_starts_another_compiler(self):
        entered, release = threading.Event(), threading.Event()
        results = []
        def block(argv, *args, **kwargs):
            if argv[0] == "pkg-config":
                entered.set()
                if not release.wait(5):
                    raise RuntimeError("concurrent recovery blocked instead of returning")
            return self.tools(argv)
        self.command.side_effect = block
        thread = threading.Thread(target=lambda: results.append(self.recover()))
        thread.start()
        try:
            self.assertTrue(entered.wait(5))
            self.assertEqual(self.recover(), 0)
            self.assertEqual(self.command.call_count, 1)
        finally:
            release.set()
            thread.join(5)
        self.assertEqual(results, [0])
        self.assertEqual(self.plugin.read_bytes(), FAKE_ELF)


if __name__ == "__main__":
    unittest.main()
