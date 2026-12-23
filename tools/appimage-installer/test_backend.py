"""Offline graphical source installer protocol tests using a private home, controlling PTY and inert release fixture."""
import errno
import hashlib
import io
import os
from pathlib import Path
import pty
import runpy
import shlex
import shutil
import subprocess
import tarfile
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
CORE = (HERE / "bootstrap.py").read_bytes()
STAGES = ["WINPOINT_STAGE " + name for name in ("checking", "downloading", "extracting", "building", "installing", "completed")]


def package(prebuilt=False):
    body = b"""#!/bin/sh
set -eu
test -t 0 && test -t 1 && test -t 2 || exit 98
test -z "${WIN11_NO_SESSION:-}${WIN11_BUILD_DIR:-}${WIN11_NATIVE_BUILD_DIR:-}" || exit 97
test "$WINPOINT_SETUP_GUI" = 1 || exit 94
test "$WINPOINT_LEGACY_PAUSE_SUPERVISED" = 1 || exit 90
test "$PWD" = "$HOME"/.winpoint-*/winpoint-1.0.0 || exit 96
echo WINPOINT_STAGE building
test "$WINPOINT_SETUP_CANCEL_FILE" = "${PWD%/*}/cancel" || exit 91
if [ "$MODE" = "build-cancel" ]; then
    kill -INT "$PPID"
    for i in 1 2 3 4 5 6 7 8 9 10; do
        [ ! -e "$WINPOINT_SETUP_CANCEL_FILE" ] || exit 130
        sleep 0.05
    done
    exit 92
fi
echo WINPOINT_STAGE installing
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
        files = {
            "SOURCE.json": b'{"version":"1.0.0","commit":"0123456789012345678901234567890123456789"}',
            "Cargo.toml": b'[workspace.package]\nversion = "1.0.0"\n', "Cargo.lock": b"# lock",
            "native/Cargo.toml": b"[workspace]", "native/Cargo.lock": b"# lock",
            "scripts/install.py": b"# install", "scripts/build-source.py": b"# build",
            "scripts/build.sh": b"# build", "extension/metadata.json": b"{}",
        }
        if prebuilt:
            files["bin/win11-shell"] = b"ELF"
        for name, data in files.items():
            info = tarfile.TarInfo("winpoint-1.0.0/" + name)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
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
        name = "winpoint-1.0.0-" + os.environ["ASSET_KIND"] + ".tar.gz"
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

# Keep the graphical protocol test independent of the installed desktop. The
# subprocess pause/restore behavior itself is exercised by the shared helper's tests.
PAUSE_MOCK = r'''
import os
from contextlib import contextmanager
from types import SimpleNamespace

def inspect():
    mode = os.environ.get("MIGRATION_MODE", "none")
    names = {"pause": ("win11-panel", "win11-shell"), "blocked": ("win11-gtk-explorer",), "session": ("win11-shell",)}
    state = "blocked" if mode == "session" else mode
    reason = "apps" if mode == "blocked" else "session" if mode == "session" else ""
    return SimpleNamespace(state=state, programs=names.get(mode, ()), reason=reason)

class TestPause:
    committed = False
    def commit(self):
        self.committed = True

@contextmanager
def paused(approved, lang):
    state = inspect().state
    if state == "blocked" or (state == "pause" and not approved):
        raise PauseError("Fixture refused migration pause without consent")
    pause = TestPause()
    if state == "pause":
        print("WINPOINT_NOTICE fixture pause", flush=True)
    try:
        yield pause
    finally:
        if state == "pause":
            print("WINPOINT_NOTICE fixture " + ("commit" if pause.committed else "restore"), flush=True)
'''


class Protocol(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.home = root / "home"
        self.home.mkdir()
        (root / "bootstrap.py").write_bytes(CORE + MOCKS.encode())
        helper = HERE.parents[1] / "scripts" / "upgrade_pause.py"
        (root / "upgrade_pause.py").write_bytes(helper.read_bytes() + b"\n" + PAUSE_MOCK.encode())
        self.backend = shutil.copy(HERE/"backend.py", root)
        raw = package()
        (root / "archive").write_bytes(raw)
        self.events = STAGES[:1] + [f"WINPOINT_RELEASE 1.0.0 {len(raw)}"] + STAGES[1:]

    def run_backend(self, command, lang="en", dist="ubuntu", arch="x86_64", mode="ok", status=0, session="wayland", uid=1000, abi=None, asset_kind="source", migration="none", approve_pause=False):
        env = dict(HOME=str(self.home), PATH="/usr/bin:/bin", XDG_SESSION_TYPE=session, USER_ID=str(uid),
                   WAYLAND_DISPLAY="wayland-0", XDG_CURRENT_DESKTOP="ubuntu:GNOME",
                   ARCH=arch, MODE=mode, DIST=dist, STATUS=str(status),
                   ABI=abi or arch, ASSET_KIND=asset_kind, MIGRATION_MODE=migration,
                   WIN11_NO_SESSION="1", WIN11_BUILD_DIR="/ignored", WIN11_NATIVE_BUILD_DIR="/ignored")
        if dist == "arch":
            env["HYPRLAND_INSTANCE_SIGNATURE"] = "mock"
        master, slave = pty.openpty()
        try:
            try:
                # The command gets a real controlling terminal, without connecting to any desktop.
                flags = ["--pause-winpoint"] if approve_pause else []
                result = subprocess.run(["/usr/bin/python3", "-I", "-B", self.backend, command, "--lang", lang, *flags],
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

    def test_portable_source_launcher(self):
        assemble = runpy.run_path(str(HERE/"package-source.py"))["assemble"]
        script = assemble()
        self.assertEqual(script, assemble())
        self.assertTrue(script.startswith(b"#!/bin/sh\n"))
        for path in ("wizard.py", "setup.c", "python-setup.h", "bootstrap.py", "backend.py"):
            self.assertIn((HERE/path).read_bytes(), script)
        for marker in (b"# @CHECKS@", b"# @SOURCES@", b"# @LICENSE@", b"\x7fELF", b"/usr/bin/sudo"):
            self.assertNotIn(marker, script)
        self.assertIn(b"wp_plan()", script)
        self.assertIn(b"/usr/bin/pkexec --disable-internal-agent", script)
        launcher = self.home/"WinPoint-Installer.sh"
        launcher.write_bytes(script)
        subprocess.run(["/bin/sh", "-n", launcher], check=True)
        for flags, result in ((["--help"], 0), (["--lang", "bad"], 2)):
            ran = subprocess.run(["/bin/sh", launcher, *flags], env={"HOME":str(self.home)},
                                 capture_output=True, timeout=5)
            self.assertEqual(ran.returncode, result, ran.stderr)
        self.assertEqual(list(self.home.iterdir()), [launcher])

    def test_ubuntu_wizard_dependency_consent(self):
        # Exercise the shipped package planner and consent flow with no real privilege prompt.
        launcher = runpy.run_path(str(HERE/"package-source.py"))["assemble"]().decode().split("wp_unpack()", 1)[0]
        launcher = launcher.replace("/usr/bin/pkexec", '"$HOME/authorize"').replace("/usr/bin/zenity", '"$HOME/ask"')
        launcher = launcher.replace("/usr/bin/cc", '"$HOME/compiler"')
        launcher += """
wp_tools() { return 0; }
wp_manager="$HOME/manager"
wp_package=python3
wp_prepare_wizard
"""
        for mode in ("decline", "changed", "accept"):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as home:
                root = Path(home)
                for name, body in {
                    "authorize": 'echo "$*" > "$HOME/authorized"',
                    "ask": 'echo "$*" >&2; test "$MODE" != decline',
                    "manager": """
test "$1" = --simulate || exit 1
version=2.40
if [ "$MODE" = changed ] && [ -f "$HOME/seen" ]; then version=2.41; fi
touch "$HOME/seen"
echo "Inst libc6:arm64 [2.39] ($version Ubuntu [arm64])"
while [ "$1" != install ]; do shift; done
shift
for package; do echo "Inst $package (1.0 Ubuntu [arm64])"; done
""",
                }.items():
                    (root/name).write_text("#!/bin/sh\nset -eu\n" + body)
                    (root/name).chmod(0o700)
                result = subprocess.run(["/bin/sh"], input=launcher, text=True, capture_output=True,
                                        env=dict(HOME=home, MODE=mode, PATH="/usr/bin:/bin"))
                self.assertIn("libc6:arm64 (2.39 → 2.40)", result.stderr)
                self.assertEqual(result.returncode == 0, mode == "accept", result.stderr)
                self.assertEqual((root/"authorized").exists(), mode == "accept")

    def launch(self, home, probe=0, wizard=0, held=False, terminal=False, dialogs=True):
        """Run the assembled launcher with every system program replaced by a recording stub."""
        script = runpy.run_path(str(HERE/"package-source.py"))["assemble"]().decode()
        for name in ("python3", "setsid", "flock", "gdbus", "zenity", "kdialog", "cc", "pkg-config"):
            script = script.replace("/usr/bin/" + name + " ", f'"$HOME/bin/{name}" ').replace(
                "[ -x /usr/bin/" + name + " ]", f'[ -x "$HOME/bin/{name}" ]')
        script = script.replace('\nwp_launch "$@"\n', """
wp_platform() { wp_manager="$HOME/manager"; wp_package=python3; }
wp_tools() { [ -e "$HOME/tools" ]; }
wp_prepare_wizard() { echo prepare >> "$HOME/log"; : > "$HOME/tools"; }
wp_launch "$@"
""")
        root = Path(home)
        (root/"run").mkdir(mode=0o700)
        (root/"bin").mkdir()
        launcher = root/"WinPoint-Installer.sh"
        launcher.write_text(script)
        stubs = {
            "python3": """
case " $* " in
*" -c "*) exit "$PROBE" ;;
*/wizard.py*) [ -e /proc/$$/fd/9 ] && echo lock-leaked >> "$HOME/log"
              [ -r "$3" ] || echo missing-wizard >> "$HOME/log"
              echo "wizard $5" >> "$HOME/log"; exit "$WIZARD" ;;
esac
exit 99""",
            # setsid -f returns at once. Run the detached copy to completion for the log.
            "setsid": 'echo "detach $WINPOINT_SETUP_DETACHED" >> "$HOME/log"; shift; "$@" || :',
            "flock": 'exec /usr/bin/flock "$@"',
            "gdbus": 'echo activate >> "$HOME/log"',
            "zenity": 'echo "zenity $*" >> "$HOME/log"',
            "cc": """while [ "$1" != -o ]; do shift; done
printf '#!/bin/sh\\necho c-wizard >> "$HOME/log"\\n' > "$2"; chmod +x "$2"; echo cc >> LOG""",
            "pkg-config": "echo -lgtk-4",
        }
        for name, body in stubs.items():
            if name == "zenity" and not dialogs:
                continue
            # The compiler runs with an empty environment.
            (root/"bin"/name).write_text("#!/bin/sh\n" + body.replace("LOG", shlex.quote(str(root/"log"))) + "\n")
            (root/"bin"/name).chmod(0o700)
        env = dict(HOME=home, PATH="/usr/bin:/bin", XDG_RUNTIME_DIR=str(root/"run"), WAYLAND_DISPLAY="wayland-0",
                   PROBE=str(probe), WIZARD=str(wizard))
        lock = None
        if held:
            import fcntl
            lock = open(root/"run"/"winpoint-setup.lock", "a")
            fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            if terminal:
                master, slave = pty.openpty()
                try:
                    result = subprocess.run(["/bin/sh", launcher, "--lang", "nl"], env=env, stdin=slave, stdout=slave,
                                            stderr=subprocess.PIPE, timeout=20)
                finally:
                    os.close(slave)
                    os.close(master)
            else:
                result = subprocess.run(["/bin/sh", launcher, "--lang", "nl"], env=env, stdin=subprocess.DEVNULL,
                                        capture_output=True, timeout=20)
        finally:
            if lock:
                lock.close()
        log = (root/"log").read_text().split("\n")[:-1] if (root/"log").exists() else []
        self.assertEqual(list(root.glob(".winpoint-setup.*")), [])
        return result.returncode, log

    def test_launcher_opens_python_wizard_without_building(self):
        # Ubuntu 26.04 ships PyGObject and the GTK 4 typelib: no compiler, no package question.
        with tempfile.TemporaryDirectory() as home:
            self.assertEqual(self.launch(home), (0, ["detach python", "wizard nl"]))
        with tempfile.TemporaryDirectory() as home:
            self.assertEqual(self.launch(home, wizard=1), (0, ["detach python", "wizard nl"]))

    def test_launcher_falls_back_to_the_c_wizard(self):
        with tempfile.TemporaryDirectory() as home:
            self.assertEqual(self.launch(home, probe=1), (0, ["detach c", "prepare", "cc", "c-wizard"]))
        # The wizard exits 3 when GTK cannot start, before any window was shown.
        with tempfile.TemporaryDirectory() as home:
            self.assertEqual(self.launch(home, wizard=3), (0, ["detach python", "wizard nl", "prepare", "cc", "c-wizard"]))
        # Without zenity or kdialog the C route keeps its terminal for the text consent.
        with tempfile.TemporaryDirectory() as home:
            code, log = self.launch(home, probe=1, terminal=True, dialogs=False)
            self.assertEqual((code, log), (0, ["prepare", "cc", "c-wizard"]))

    def test_launcher_runs_one_setup_at_a_time(self):
        with tempfile.TemporaryDirectory() as home:
            self.assertEqual(self.launch(home, held=True), (0, ["detach python", "activate"]))

    def test_same_bootstrap_as_quick_install(self):
        shell = (HERE.parent/"quickinstall"/"install.sh").read_bytes()
        self.assertEqual(CORE, shell.split(b"<<'WINPOINT_PY'\n", 1)[1].split(b"\nWINPOINT_PY\n", 1)[0]+b"\n")

    def test_arm_install_and_hyprland_flags(self):
        raw = package()
        (Path(self.backend).parent/"archive").write_bytes(raw)
        events = STAGES[:1] + [f"WINPOINT_RELEASE 1.0.0 {len(raw)}"] + STAGES[1:]
        for dist, target, flags in (("ubuntu","ubuntu","--lang en"),("arch","hyprland","--hyprland --lang en")):
            with self.subTest(dist=dist):
                self.assertEqual(self.run_backend("probe", arch="aarch64", dist=dist, mode="offline"),
                                 (0, ["WINPOINT_PROBE_OK "+target]))
                self.assertEqual(self.run_backend("install", arch="aarch64", dist=dist),
                                 (0, events[:-1] + ["fixture "+flags, STAGES[-1]]))

    def test_missing_or_mislabeled_source(self):
        for lang in ("nl", "en"):
            code, lines = self.run_backend("install", lang, arch="aarch64", asset_kind="linux-aarch64")
            self.assertEqual(code, 1)
            self.assertEqual(lines[:-1], STAGES[:1])
            self.assertIn("bronpakket" if lang == "nl" else "source package", lines[-1])
        (Path(self.backend).parent/"archive").write_bytes(package(prebuilt=True))
        code, lines = self.run_backend("install", arch="aarch64")
        self.assertEqual(code, 1)
        self.assertEqual(lines[-2], STAGES[2])
        self.assertIn("source package", lines[-1])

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

    def test_migration_probe_reports_taskbar_or_open_apps_without_downloading(self):
        self.assertEqual(self.run_backend("probe", migration="pause", mode="offline"),
                         (0, ["WINPOINT_MIGRATION pause", "WINPOINT_MIGRATION_DETAILS win11-panel, win11-shell", "WINPOINT_PROBE_OK ubuntu"]))
        self.assertEqual(self.run_backend("probe", migration="blocked", mode="offline"),
                         (0, ["WINPOINT_MIGRATION blocked File Explorer", "WINPOINT_MIGRATION_DETAILS win11-gtk-explorer", "WINPOINT_PROBE_OK ubuntu"]))
        self.assertEqual(self.run_backend("probe", migration="session", mode="offline"),
                         (0, ["WINPOINT_MIGRATION session Desktop", "WINPOINT_MIGRATION_DETAILS win11-shell", "WINPOINT_PROBE_OK ubuntu"]))

    def test_install_checks_migration_before_network_and_requires_consent(self):
        for state, approved, message in (("blocked", True, "Close all open WinPoint apps"),
                                         ("pause", False, "WinPoint is still running")):
            code, lines = self.run_backend("install", migration=state, approve_pause=approved, mode="offline")
            self.assertEqual(code, 1)
            self.assertEqual(lines[:-1], STAGES[:1])
            self.assertIn(message, lines[-1])

    def test_approved_migration_commits_only_on_success_and_restores_on_failure(self):
        code, lines = self.run_backend("install", migration="pause", approve_pause=True)
        self.assertEqual(code, 0)
        self.assertLess(lines.index("WINPOINT_NOTICE fixture pause"), lines.index("WINPOINT_STAGE building"))
        self.assertIn("WINPOINT_NOTICE fixture commit", lines)
        self.assertNotIn("WINPOINT_NOTICE fixture restore", lines)
        code, lines = self.run_backend("install", migration="pause", approve_pause=True, status=37)
        self.assertEqual(code, 37)
        self.assertIn("WINPOINT_NOTICE fixture restore", lines)
        self.assertNotIn("WINPOINT_NOTICE fixture commit", lines)
        code, lines = self.run_backend("install", migration="pause", approve_pause=True, mode="build-cancel")
        self.assertEqual(code, 130)
        self.assertIn("WINPOINT_NOTICE fixture restore", lines)

    def test_refusal_precedes_network(self):
        self.assertEqual(self.run_backend("probe", "nl", arch="armv7l", mode="offline"),
                         (1, ["WINPOINT_ERROR Gebruik een 64-bits Linux-systeem op ARM64 of x86-64."]))
        self.assertEqual(self.run_backend("install", arch="aarch64", abi="x86_64", mode="offline"),
                         (1, [STAGES[0], "WINPOINT_ERROR Use 64-bit Linux on ARM64 or x86-64."]))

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
        status, lines = self.run_backend("install", mode="build-cancel")
        self.assertEqual(status, 130)
        self.assertEqual(lines[:5], self.events[:5])
        self.assertTrue(lines[-1].startswith("WINPOINT_ERROR Installation cancelled."))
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
