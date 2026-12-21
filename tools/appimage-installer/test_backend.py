"""Offline AppImage protocol tests using a private home, controlling PTY and inert release fixture."""
import errno
import hashlib
import io
import os
from pathlib import Path
import pty
import shutil
import subprocess
import tarfile
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
CORE = (HERE / "bootstrap.py").read_bytes()
STAGES = ["WINPOINT_STAGE " + name for name in ("checking", "downloading", "extracting", "installing", "completed")]


def package(arch="x86_64"):
    body = b"""#!/bin/sh
set -eu
test -t 0 && test -t 1 && test -t 2 || exit 98
test -z "${WIN11_NO_SESSION:-}${WIN11_BUILD_DIR:-}${WIN11_NATIVE_BUILD_DIR:-}" || exit 97
test "$WINPOINT_SETUP_GUI" = 1 || exit 94
test "$PWD" = "$HOME"/.winpoint-*/winpoint-1.0.0 || exit 96
if [ "$MODE" = "late-cancel" ]; then
    kill -INT "$PPID"
    trap 'exit 47' INT
    kill -INT "$$"
    exit 95
fi
if [ "$MODE" = "notice" ]; then
    printf 'WINPOINT_NOTICE Building Acrylic locally.\nWINPOINT_WARNING Acrylic unavailable.\n' >&2
fi
printf 'fixture %s' "$*" > /dev/tty
exit "$STATUS"
"""
    blob = io.BytesIO()
    with tarfile.open(fileobj=blob, mode="w:gz") as tar:
        info = tarfile.TarInfo("winpoint-1.0.0/scripts/install.sh")
        info.size = len(body)
        info.mode = 0o755
        tar.addfile(info, io.BytesIO(body))
        info = tarfile.TarInfo("winpoint-1.0.0/bin/win11-shell")
        info.size = 64
        info.mode = 0o755
        header = bytearray(info.size)
        header[:7] = b"\x7fELF\x02\x01\x01"
        header[16:18] = (3).to_bytes(2, "little")
        header[18:20] = {"x86_64":62,"aarch64":183}[arch].to_bytes(2, "little")
        tar.addfile(info, io.BytesIO(header))
    return blob.getvalue()


# Only mock the OS information and incoming HTTP responses, in the temporary copy.
MOCKS = r'''
import signal
platform.system = lambda: "Linux"
platform.machine = lambda: os.environ["ARCH"]
_read_arch = elf_arch
elf_arch = lambda p: os.environ["ABI"] if p == Path("/proc/self/exe") else _read_arch(p)
os.geteuid = lambda: int(os.environ["USER_ID"])
platform.freedesktop_os_release = lambda: {"ID": os.environ["DIST"], "VERSION_ID":"26.10"}
_real_file = Path.is_file
Path.is_file = lambda p: str(p) in ("/usr/bin/gnome-shell", "/etc/arch-release") or _real_file(p)
shutil.which = lambda x: "/usr/bin/" + x
class Response(io.BytesIO):
    status = 200
    headers = {}

class Offline:
    def open(self, request, timeout):
        mode = os.environ["MODE"]
        if mode == "cancel":
            raise KeyboardInterrupt
        if mode == "offline":
            raise urllib.error.URLError("fixture-private-value")
        if mode == "disk-full":
            raise OSError(28, "fixture-private-path")
        if mode == "permissions":
            raise PermissionError(13, "fixture-private-path")
        raw = Path(__file__).with_name("archive").read_bytes()
        name = "winpoint-1.0.0-linux-" + os.environ["ASSET_ARCH"] + ".tar.gz"
        url = RELEASES + "/download/v1.0.0/" + name
        if mode == "early-cancel" and request.full_url == url:
            os.kill(os.getpid(), signal.SIGINT)
        sha = (hashlib.sha256(raw).hexdigest()+"  "+name+"\n").encode()
        assets = [dict(name=name+suffix, browser_download_url=url+suffix, state="uploaded", size=len(body),
                       digest="sha256:"+hashlib.sha256(body).hexdigest()) for suffix, body in (("",raw),(".sha256",sha))]
        info = dict(tag_name="v1.0.0", draft=False, prerelease=False, html_url=RELEASES+"/tag/v1.0.0", assets=assets)
        if mode == "corrupt":
            raw = b"!" + raw[1:]
        return Response({LATEST:json.dumps(info).encode(), url:raw, url+".sha256":sha}[request.full_url])

urllib.request.build_opener = lambda *a: Offline()
'''


class Protocol(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.home = root / "home"
        self.home.mkdir()
        (root / "bootstrap.py").write_bytes(CORE + MOCKS.encode())
        self.backend = shutil.copy(HERE/"backend.py", root)
        raw = package()
        (root / "archive").write_bytes(raw)
        self.events = STAGES[:1] + [f"WINPOINT_RELEASE 1.0.0 {len(raw)}"] + STAGES[1:]

    def run_backend(self, command, lang="en", dist="ubuntu", arch="x86_64", mode="ok", status=0, session="wayland", uid=1000, abi=None, asset_arch=None):
        env = dict(HOME=str(self.home), PATH="/usr/bin:/bin", XDG_SESSION_TYPE=session, USER_ID=str(uid),
                   WAYLAND_DISPLAY="wayland-0", XDG_CURRENT_DESKTOP="ubuntu:GNOME",
                   ARCH=arch, MODE=mode, DIST=dist, STATUS=str(status),
                   ABI=abi or arch, ASSET_ARCH=asset_arch or arch,
                   WIN11_NO_SESSION="1", WIN11_BUILD_DIR="/ignored", WIN11_NATIVE_BUILD_DIR="/ignored")
        if dist == "arch":
            env["HYPRLAND_INSTANCE_SIGNATURE"] = "mock"
        master, slave = pty.openpty()
        try:
            try:
                # The command gets a real controlling terminal, without connecting to any desktop.
                result = subprocess.run(["/usr/bin/python3", "-I", "-B", self.backend, command, "--lang", lang],
                                        cwd=self.home, env=env, pass_fds=(slave,), preexec_fn=lambda: os.login_tty(slave),
                                        timeout=8)
            finally:
                os.close(slave)
            output = b""
            while True:
                try:
                    data = os.read(master, 8192)
                except OSError as exc:
                    if exc.errno == errno.EIO:
                        break
                    raise
                if not data:
                    break
                output += data
        finally:
            os.close(master)
        self.assertEqual(list(self.home.iterdir()), [])
        return result.returncode, output.decode().splitlines()

    def test_same_bootstrap_as_quick_install(self):
        shell = (HERE.parent/"quickinstall"/"install.sh").read_bytes()
        self.assertEqual(CORE, shell.split(b"<<'WINPOINT_PY'\n", 1)[1].split(b"\nWINPOINT_PY\n", 1)[0]+b"\n")

    def test_arm_install_and_hyprland_flags(self):
        raw = package("aarch64")
        (Path(self.backend).parent/"archive").write_bytes(raw)
        events = STAGES[:1] + [f"WINPOINT_RELEASE 1.0.0 {len(raw)}"] + STAGES[1:]
        for dist, target, flags in (("ubuntu","ubuntu","--lang en"),("arch","hyprland","--hyprland --lang en")):
            with self.subTest(dist=dist):
                self.assertEqual(self.run_backend("probe", arch="aarch64", dist=dist, mode="offline"),
                                 (0, ["WINPOINT_PROBE_OK "+target]))
                self.assertEqual(self.run_backend("install", arch="aarch64", dist=dist),
                                 (0, events[:-1] + ["fixture "+flags, STAGES[-1]]))

    def test_missing_arm_and_mislabeled_packages(self):
        for lang in ("nl", "en"):
            code, lines = self.run_backend("install", lang, arch="aarch64", asset_arch="x86_64")
            self.assertEqual(code,1)
            self.assertEqual(lines[:-1], STAGES[:1])
            self.assertIn("aarch64", lines[-1])
            code, lines = self.run_backend("install", lang, arch="aarch64")  # Native name, foreign ELF.
            self.assertEqual(code,1)
            self.assertEqual(lines[:-1], self.events[:4])
            self.assertIn("aarch64", lines[-1])

    def test_real_probe_refuses_nonterminal(self):
        result = subprocess.run(["/usr/bin/python3", "-I", "-B", HERE/"backend.py", "probe", "--lang", "nl"],
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=8)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, b"WINPOINT_ERROR Start WinPoint Setup als gewone gebruiker, zonder sudo.\n")
        self.assertEqual(result.stderr, b"")

    def test_graphical_session_refusals(self):
        for lang, session, user in (
                ("en", "in a Wayland session. Sign out and choose Wayland when signing in again.", "as a regular user, without sudo."),
                ("nl", "in een Wayland-sessie. Meld je af en kies Wayland bij de volgende aanmelding.", "als gewone gebruiker, zonder sudo.")):
            self.assertEqual(self.run_backend("probe", lang, session="x11"),
                             (1, ["WINPOINT_ERROR Start WinPoint Setup " + session]))
            self.assertEqual(self.run_backend("probe", lang, uid=0),
                             (1, ["WINPOINT_ERROR Start WinPoint Setup " + user]))

    def test_supported_probe_does_not_download(self):
        for dist, target in [("ubuntu", "ubuntu"), ("arch", "hyprland")]:
            self.assertEqual(self.run_backend("probe", dist=dist, mode="offline"), (0, ["WINPOINT_PROBE_OK "+target]))

    def test_refusal_precedes_network(self):
        self.assertEqual(self.run_backend("probe", "nl", arch="armv7l", mode="offline"),
                         (1, ["WINPOINT_ERROR Gebruik een 64-bits Linux-systeem en kies het installatiebestand voor je processor (ARM64 of x86-64)."]))
        self.assertEqual(self.run_backend("install", arch="aarch64", abi="x86_64", mode="offline"),
                         (1, [STAGES[0], "WINPOINT_ERROR Use a 64-bit Linux system and select the installer for your processor (ARM64 or x86-64)."]))

    def test_stage_order_tty_options_and_missing_final_newline(self):
        for dist, lang, flags in [("ubuntu", "en", "--lang en"), ("arch", "nl", "--hyprland --lang nl")]:
            self.assertEqual(self.run_backend("install", lang, dist), (0, self.events[:-1] + ["fixture "+flags, STAGES[-1]]))

    def test_preserve_failure(self):
        status, lines = self.run_backend("install", "nl", status=37)
        self.assertEqual(status, 37)
        self.assertEqual(lines[:-1], self.events[:-1] + ["fixture --lang nl"])
        self.assertTrue(lines[-1].startswith("WINPOINT_ERROR De installatie is gestopt met foutcode 37."))

    def test_optional_plugin_messages_and_success(self):
        self.assertEqual(self.run_backend("install", dist="arch", mode="notice"),
                         (0, self.events[:-1] + ["WINPOINT_NOTICE Building Acrylic locally.",
                                                "WINPOINT_WARNING Acrylic unavailable.",
                                                "fixture --hyprland --lang en", STAGES[-1]]))

    def test_corrupt_download(self):
        self.assertEqual(self.run_backend("install", mode="corrupt"),
                         (1, self.events[:3] + ["WINPOINT_ERROR The downloaded file does not match the official download. Select Try again to download a new copy."]))

    def test_cancel_before_and_after_install_boundary(self):
        self.assertEqual(self.run_backend("install", mode="early-cancel"),
                         (130, self.events[:3] + ["WINPOINT_ERROR Installation cancelled. You can try again later."]))
        # A late GUI interrupt leaves the backend waiting for the real exit status.
        # The fixture handles its own SIGINT and exits 47, proving it did not inherit SIG_IGN.
        status, lines = self.run_backend("install", mode="late-cancel")
        self.assertEqual(status, 47)
        self.assertEqual(lines[:5], self.events[:5])
        self.assertTrue(lines[-1].startswith("WINPOINT_ERROR Installation stopped with error code 47."))

    def test_cancel_and_private_network_error(self):
        self.assertEqual(self.run_backend("install", mode="cancel"),
                         (130, [STAGES[0], "WINPOINT_ERROR Installation cancelled. You can try again later."]))
        code, lines = self.run_backend("install", "nl", mode="offline")
        self.assertEqual(code, 1)
        self.assertEqual(len(lines), 2)
        self.assertTrue(lines[-1].startswith("WINPOINT_ERROR Download mislukt."))
        self.assertNotIn("fixture-private", lines[-1])

    def test_actionable_storage_errors(self):
        for mode, message in (("disk-full", "Er is onvoldoende vrije schijfruimte. Maak ruimte vrij en probeer het opnieuw."),
                              ("permissions", "WinPoint kan niet naar de installatiemap schrijven. Controleer de toegangsrechten en probeer het opnieuw.")):
            self.assertEqual(self.run_backend("install", lang="nl", mode=mode),
                             (1, [STAGES[0], "WINPOINT_ERROR "+message]))


if __name__ == "__main__":
    unittest.main(verbosity=2)
