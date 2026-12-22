#!/usr/bin/env python3
"""Temporarily stop an owned WinPoint installation before its one-time name migration.

The GUI and terminal installer use the same read-only inspection and lifetime guard.
The ordinary installer still checks for legacy programs at the actual transaction.
"""

import argparse
import ast
from contextlib import contextmanager
import json
import locale
import os
from pathlib import Path
import shlex
import signal
import stat
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple


OLD_UUID = "win11-gnome@win11shell.local"
OLD_MAGIC = "win11-gnome-rust-host-v1\n"
SHELL_PROGRAMS = {"win11-panel", "win11-shell"}
OLD_PROGRAMS = {
    "win11-explorer", "win11-panel", "win11-app", "win11-launch", "win11-index-worker",
    "win11-image-worker", "win11-default-apps", "win11-installer", "win11-software-worker",
    "win11-shell", "win11-calendar", "win11-gtk-explorer", "win11-gtk-settings",
    "win11-gtk-taskmgr", "win11-gtk-alles", "win11-gtk-disks", "win11-gtk-defaultapps",
    "win11-gtk-installer",
}
# The independent win11-file-portal never writes the settings/calendar being migrated.
EXTENSION_KEYS = ("enabled-extensions", "disabled-extensions")
PROC = Path("/proc")


class PauseError(RuntimeError):
    """The old desktop could not be paused or safely restored."""


class Process(NamedTuple):
    pid: int
    name: str
    exe: str
    start: int


class Inspection(NamedTuple):
    state: str
    programs: tuple[str, ...]
    reason: str = ""
    session: str = ""


class Pause:
    def __init__(self):
        self.committed = False

    def commit(self):
        self.committed = True


def _language(lang=None):
    value = lang if lang not in (None, "auto") else None
    value = value or os.environ.get("WIN11_LANG")
    if value in (None, "auto"):
        value = os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or locale.getlocale()[0] or "en"
    return "nl" if value.lower().startswith("nl") else "en"


def _tr(lang, nl, en):
    return nl if _language(lang) == "nl" else en


def _prefix():
    return Path(os.environ.get("WIN11_INSTALL_PREFIX", Path.home()/".local"))


def _config():
    return Path(os.environ.get("XDG_CONFIG_HOME", Path.home()/".config"))


def _data():
    return Path(os.environ.get("XDG_DATA_HOME", Path.home()/".local/share"))


def _owned(path, kind):
    try:
        info = path.lstat()
        return info.st_uid == os.geteuid() and kind(info.st_mode)
    except OSError:
        return False


def _legacy_owned(prefix):
    payload = prefix/"share/win11-gnome"
    marker = payload/".win11-gnome-owned"
    try:
        return (_owned(payload, stat.S_ISDIR) and _owned(marker, stat.S_ISREG)
                and marker.read_text() == OLD_MAGIC)
    except (OSError, UnicodeError):
        return False


def _read_process(pid, paths):
    folder = PROC/str(pid)
    try:
        if folder.stat().st_uid != os.getuid():
            return None
        exe = os.readlink(folder/"exe").removesuffix(" (deleted)")
        if exe not in paths:
            return None
        # stat's comm field may contain spaces and parentheses. The 22nd field is
        # process starttime (the 20th after the closing parenthesis).
        start = int((folder/"stat").read_text().rsplit(")", 1)[1].split()[19])
        return Process(pid, paths[exe], exe, start)
    except (OSError, ValueError, IndexError):
        return None


def _paths(prefix):
    bindir = prefix/"bin"
    return {str(folder/name): name for folder in (bindir, bindir.resolve()) for name in OLD_PROGRAMS}


def _processes(prefix):
    paths = _paths(prefix)
    active = []
    for folder in PROC.iterdir():
        if folder.name.isdigit():
            process = _read_process(int(folder.name), paths)
            if process:
                active.append(process)
    return active


def _session():
    if os.environ.get("XDG_SESSION_TYPE") != "wayland":
        return ""
    runtime = os.environ.get("XDG_RUNTIME_DIR", "")
    display = os.environ.get("WAYLAND_DISPLAY", "")
    if not runtime or not display:
        return ""
    socket = Path(display) if Path(display).is_absolute() else Path(runtime)/display
    if not _owned(socket, stat.S_ISSOCK):
        return ""
    if os.environ.get("HYPRLAND_INSTANCE_SIGNATURE"):
        return "hyprland"
    desktops = os.environ.get("XDG_CURRENT_DESKTOP", "").lower().split(":")
    return "gnome" if "gnome" in desktops or "ubuntu" in desktops else ""


def _same_session(process, session):
    try:
        values = dict(part.split(b"=", 1) for part in (PROC/str(process.pid)/"environ").read_bytes().split(b"\0") if b"=" in part)
    except OSError:
        return False
    current = ("XDG_RUNTIME_DIR", "WAYLAND_DISPLAY")
    if session == "hyprland":
        current += ("HYPRLAND_INSTANCE_SIGNATURE",)
    elif values.get(b"HYPRLAND_INSTANCE_SIGNATURE"):
        return False
    return all(os.fsencode(os.environ.get(key, "")) == values.get(key.encode()) for key in current)


def _run(*argv):
    env = {**os.environ, "LC_ALL": "C"}
    return subprocess.run(argv, env=env, text=True, capture_output=True, timeout=15, check=True)


def _gnome_extension_owned():
    extension = _data()/"gnome-shell/extensions"/OLD_UUID
    metadata = extension/"metadata.json"
    try:
        if not (_owned(extension, stat.S_ISDIR) and _owned(metadata, stat.S_ISREG)
                and json.loads(metadata.read_text()).get("uuid") == OLD_UUID):
            return False
        info = _run("/usr/bin/gnome-extensions", "info", OLD_UUID).stdout
        return (any(line.strip() == f"Path: {extension}" for line in info.splitlines())
                and "State: ACTIVE" in info and "Enabled: Yes" in info
                and OLD_UUID not in _gnome_list("disabled-extensions"))
    except (OSError, ValueError, AttributeError, subprocess.SubprocessError):
        return False


def _hypr_launcher(prefix):
    launcher = prefix/"bin/winpoint-hyprland"
    if not _owned(launcher, stat.S_ISREG) or not os.access(launcher, os.X_OK):
        return None
    try:
        lines = launcher.read_text().splitlines()
        expected = [f"BIN_PANEL={shlex.quote(str(prefix/'bin/win11-panel'))}",
                    f"BIN_SHELL={shlex.quote(str(prefix/'bin/win11-shell'))}",
                    f"SESSION_MARK={shlex.quote(str(_config()/'winpoint/session'))}"]
        if lines[0] != "#!/bin/sh" or not all(line in lines for line in expected):
            return None
    except (OSError, IndexError, UnicodeError):
        return None
    return launcher


def inspect():
    """Return the migration decision without changing the session or installation."""
    prefix = _prefix()
    processes = _processes(prefix)
    if not processes:
        return Inspection("none", ())
    names = tuple(sorted({process.name for process in processes}))
    if not _legacy_owned(prefix):
        return Inspection("blocked", names, "ownership")
    if set(names) - SHELL_PROGRAMS:
        return Inspection("blocked", names, "apps")
    session = _session()
    if not session or not all(_same_session(process, session) for process in processes):
        return Inspection("blocked", names, "session")
    if not hasattr(os, "pidfd_open") or not hasattr(signal, "pidfd_send_signal"):
        return Inspection("blocked", names, "session")
    if session == "gnome" and not _gnome_extension_owned():
        return Inspection("blocked", names, "session")
    if session == "hyprland":
        marker = _config()/"winpoint/session"
        if _hypr_launcher(prefix) is None or (os.path.lexists(marker) and not _owned(marker, stat.S_ISREG)):
            return Inspection("blocked", names, "session")
    return Inspection("pause", names, session=session)


def program_labels(programs, lang):
    """Friendly app names for confirmation; original program names remain available."""
    labels = {
        "panel": ("Taakbalk", "Taskbar"), "shell": ("Bureaublad", "Desktop"),
        "explorer": ("Verkenner", "File Explorer"), "settings": ("Instellingen", "Settings"),
        "taskmgr": ("Taakbeheer", "Task Manager"), "alles": ("Alles", "Search"),
        "disks": ("Schijven", "Disks"), "defaultapps": ("Standaard-apps", "Default apps"),
        "installer": ("App Installer", "App Installer"), "calendar": ("Agenda", "Calendar"),
        "app": ("WinPoint-app", "WinPoint app"),
    }
    result = []
    for name in programs:
        kind = name.removeprefix("win11-").removeprefix("gtk-")
        label = _tr(lang, *labels[kind]) if kind in labels else name
        if label not in result:
            result.append(label)
    return tuple(result)


def blocked_message(report, lang):
    names = ", ".join(program_labels(report.programs, lang))
    if report.reason == "apps":
        return _tr(lang, f"Sluit eerst alle geopende WinPoint-apps ({names}) en probeer het opnieuw.",
                   f"Close all open WinPoint apps ({names}) and try again.")
    return _tr(lang, f"De actieve WinPoint-omgeving kan niet veilig automatisch worden gepauzeerd ({names}). Meld je af en aan in Ubuntu of stop WinPoint op Omarchy en probeer het opnieuw.",
               f"The active WinPoint desktop cannot safely be paused automatically ({names}). Sign out and into Ubuntu or stop WinPoint on Omarchy, then try again.")


def _gnome_list(key):
    text = _run("/usr/bin/gsettings", "get", "org.gnome.shell", key).stdout.strip().removeprefix("@as ")
    values = ast.literal_eval(text)
    if not isinstance(values, list) or not all(isinstance(item, str) for item in values):
        raise ValueError(key)
    return values


def _restore_gnome(original):
    # Restore the former UUID alone using fresh lists. Do not disturb user changes
    # to other extensions or move them relative to each other.
    for key, previous in original.items():
        current = _gnome_list(key)
        if (OLD_UUID in current) == (OLD_UUID in previous):
            continue
        if OLD_UUID in previous:
            current.insert(min(previous.index(OLD_UUID), len(current)), OLD_UUID)
        else:
            current = [uuid for uuid in current if uuid != OLD_UUID]
        _run("/usr/bin/gsettings", "set", "org.gnome.shell", key, repr(current))
    deadline = time.monotonic() + 8
    prefix = _prefix()
    while time.monotonic() < deadline:
        membership_restored = all((OLD_UUID in _gnome_list(key)) == (OLD_UUID in previous)
                                  for key, previous in original.items())
        if membership_restored:
            try:
                info = _run("/usr/bin/gnome-extensions", "info", OLD_UUID).stdout
                if "State: ACTIVE" in info and "Enabled: Yes" in info:
                    return
            except subprocess.SubprocessError:
                # GNOME's separate Extensions D-Bus service can exit while the
                # shell itself resumes. Verify its exact old programs instead.
                active = [process for process in _processes(prefix) if process.name in SHELL_PROGRAMS]
                if (_legacy_owned(prefix) and {process.name for process in active} == SHELL_PROGRAMS
                        and all(_same_session(process, "gnome") for process in active)):
                    return
        time.sleep(0.1)
    raise RuntimeError("GNOME extension did not reactivate")


def _disable_gnome():
    _run("/usr/bin/gnome-extensions", "disable", OLD_UUID)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if OLD_UUID in _gnome_list("disabled-extensions"):
            info = _run("/usr/bin/gnome-extensions", "info", OLD_UUID).stdout
            if "State: ACTIVE" not in info and "Enabled: Yes" not in info:
                return
        time.sleep(0.1)
    raise RuntimeError("GNOME extension did not deactivate")


def _signal_process(process, prefix, session):
    # Open a stable kernel process handle first, then verify the exact executable,
    # UID, start time and graphical session again. A reused PID is never signalled.
    try:
        fd = os.pidfd_open(process.pid)
    except ProcessLookupError:
        return
    try:
        if _read_process(process.pid, _paths(prefix)) == process and _same_session(process, session):
            try:
                signal.pidfd_send_signal(fd, signal.SIGTERM)
            except ProcessLookupError:
                pass
    finally:
        os.close(fd)


def _stop_shell(prefix, session, lang):
    deadline = time.monotonic() + 10
    signalled = set()
    while True:
        active = _processes(prefix)
        if not active:
            return
        names = tuple(sorted({process.name for process in active}))
        if set(names) - SHELL_PROGRAMS:
            raise PauseError(blocked_message(Inspection("blocked", names, "apps"), lang))
        if not all(_same_session(process, session) for process in active):
            raise PauseError(blocked_message(Inspection("blocked", names, "session"), lang))
        if time.monotonic() >= deadline:
            raise PauseError(_tr(lang, "WinPoint stopt niet. Meld je af en aan zonder WinPoint en probeer het opnieuw.",
                                 "WinPoint did not stop. Sign out and back in without WinPoint and try again."))
        for process in active:
            if process not in signalled:
                _signal_process(process, prefix, session)
                signalled.add(process)
        time.sleep(0.1)


def _run_hypr_off(launcher):
    # The installed 0.9.50 helper's --off branch force-kills PIDs after 1.5 s.
    # We already stopped and verified the old processes using pidfds, so keep
    # its compositor/native-shell cleanup but make that legacy PID loop empty.
    # Do not signal a previously absent process that appears in the tiny gap.
    source = launcher.read_text()
    start = "find_pids() {\n"
    end = "\n}\nis_running() {\n"
    if source.count(start) != 1 or source.count(end) != 1:
        raise RuntimeError("Unknown WinPoint Hyprland launcher layout")
    first, body = source.split(start, 1)
    _, remainder = body.split(end, 1)
    cleanup = first + "find_pids() { return 0; }\nis_running() {\n" + remainder
    subprocess.run(["/bin/sh", "-s", "--", "--off"], input=cleanup, text=True,
                   capture_output=True, timeout=15, check=True)


def _snapshot_marker(path):
    if not os.path.lexists(path):
        return None
    if not _owned(path, stat.S_ISREG):
        raise RuntimeError("Invalid WinPoint sign-in marker")
    return path.read_bytes(), stat.S_IMODE(path.stat().st_mode)


def _restore_marker(path, original):
    if original is None:
        return
    if os.path.lexists(path):
        if _snapshot_marker(path) != original:
            raise RuntimeError("WinPoint sign-in marker changed during setup")
        return
    data, mode = original
    fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW, mode)
    with os.fdopen(fd, "wb") as stream:
        os.fchmod(stream.fileno(), mode)
        stream.write(data)


@contextmanager
def paused(approved, lang):
    """Leave the legacy shell stopped only if the caller commits a successful install."""
    decision = inspect()
    result = Pause()
    if decision.state == "none":
        yield result
        return
    if decision.state == "blocked":
        raise PauseError(blocked_message(decision, lang))
    if not approved:
        raise PauseError(_tr(lang, "WinPoint draait nog. Sta tijdelijk pauzeren toe om te installeren, of sluit WinPoint eerst af.",
                             "WinPoint is still running. Allow temporary pausing to install, or close WinPoint first."))
    prefix = _prefix()
    gnome_original = None
    marker_original = None
    marker = _config()/"winpoint/session"
    launcher = None
    hypr_modified = False
    try:
        if decision.session == "gnome":
            gnome_original = {key: _gnome_list(key) for key in EXTENSION_KEYS}
            _disable_gnome()
        else:
            launcher = _hypr_launcher(prefix)
            if launcher is None:
                raise RuntimeError("Trusted legacy Hyprland launcher missing")
            marker_original = _snapshot_marker(marker)
            hypr_modified = True
        _stop_shell(prefix, decision.session, lang)
        if launcher is not None:
            _run_hypr_off(launcher)
            if _processes(prefix):
                raise RuntimeError("Legacy process restarted while turning off WinPoint")
    except BaseException as exc:
        try:
            _recover(prefix, gnome_original, marker, marker_original, hypr_modified, restore_shell=True)
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as recovery:
            raise PauseError(_recovery_error(lang)) from recovery
        if isinstance(exc, (PauseError, KeyboardInterrupt, SystemExit)):
            raise
        if not isinstance(exc, (OSError, ValueError, RuntimeError, subprocess.SubprocessError)):
            raise
        raise PauseError(_tr(lang, "WinPoint kon niet veilig worden gepauzeerd. Meld je af en aan zonder WinPoint en probeer het opnieuw.",
                             "WinPoint could not be safely paused. Sign out and back in without WinPoint, then try again.")) from exc
    try:
        yield result
    finally:
        try:
            _recover(prefix, gnome_original, marker, marker_original, hypr_modified, restore_shell=not result.committed)
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
            raise PauseError(_recovery_error(lang)) from exc


def _recovery_error(lang):
    return _tr(lang, "WinPoint kon niet automatisch worden hersteld. Sla je werk op en meld je af en weer aan.",
               "WinPoint could not be restored automatically. Save your work, sign out and back in.")


def _recover(prefix, gnome_original, marker, marker_original, hypr_modified, restore_shell):
    if gnome_original is not None and restore_shell:
        _restore_gnome(gnome_original)
    if hypr_modified:
        _restore_marker(marker, marker_original)
        if restore_shell:
            launcher = _hypr_launcher(prefix)
            if launcher is None or not _legacy_owned(prefix):
                raise RuntimeError("Previous WinPoint installation not available for restart")
            _run(str(launcher), "--on")


def run_installer(argv, lang=None):
    """Terminal supervisor; keep the pause guard while the original installer runs."""
    lang = _language(lang)
    decision = inspect()
    approved = False
    if decision.state == "blocked":
        raise PauseError(blocked_message(decision, lang))
    if decision.state == "pause":
        if os.environ.get("WINPOINT_SETUP_GUI") == "1" and os.environ.get("WINPOINT_LEGACY_PAUSE_SUPERVISED") != "1":
            # Older graphical wrappers have no pause confirmation protocol. They
            # cannot answer the terminal prompt even when stdin is their PTY.
            raise PauseError(_tr(lang, "Download de nieuwste WinPoint Setup op winpoint.nl en kies WinPoint pauzeren en installeren.",
                                 "Download the latest WinPoint Setup at winpoint.nl and choose Pause WinPoint and install."))
        if not sys.stdin.isatty():
            raise PauseError(_tr(lang, "WinPoint draait nog. Start de installer in een terminal of gebruik de grafische setup om tijdelijk pauzeren toe te staan.",
                                 "WinPoint is still running. Run setup in a terminal or use graphical setup to allow temporary pausing."))
        prompt = _tr(lang, "WinPoint tijdelijk pauzeren? Je sessie blijft actief. Bij een mislukte of geannuleerde installatie wordt WinPoint hersteld. [j/N] ",
                     "Temporarily pause WinPoint? Your session stays active. WinPoint will be restored if setup fails or is cancelled. [y/N] ")
        approved = input(prompt).strip().lower() in ("y", "yes", "j", "ja")
        if not approved:
            return 130
    with tempfile.TemporaryDirectory(prefix="winpoint-setup-cancel-") as folder:
        # A previous graphical wrapper already owns this cancellation marker.
        # The child must keep reading that same path for cancellation to work.
        previous_cancel = os.environ.get("WINPOINT_SETUP_CANCEL_FILE")
        cancel = Path(previous_cancel) if previous_cancel else Path(folder)/"cancel"

        def request_cancel(*_):
            cancel.touch(mode=0o600, exist_ok=True)

        signal_previous = signal.signal(signal.SIGTERM, request_cancel)
        try:
            with paused(approved, lang) as guard:
                if cancel.exists():
                    return 130
                env = {**os.environ, "WINPOINT_LEGACY_PAUSE_SUPERVISED": "1",
                       "WINPOINT_SETUP_CANCEL_FILE": str(cancel)}
                child = subprocess.Popen(argv, env=env)
                try:
                    status = child.wait()
                except KeyboardInterrupt:
                    # Ctrl-C reaches the foreground installer as well. Wait for
                    # rollback before restoring the old desktop.
                    request_cancel()
                    while child.poll() is None:
                        try:
                            child.wait()
                        except KeyboardInterrupt:
                            pass
                    status = child.returncode
                if status == 0:
                    guard.commit()
        finally:
            signal.signal(signal.SIGTERM, signal_previous)
    return status if status >= 0 else 128 - status


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lang", choices=("nl", "en", "auto"), default=None)
    parser.add_argument("installer", nargs=argparse.REMAINDER)
    options = parser.parse_args(argv)
    command = options.installer
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        parser.error("an installer command is required")
    try:
        return run_installer(command, options.lang)
    except PauseError as exc:
        print(exc, file=sys.stderr)
        return 1
    except (EOFError, KeyboardInterrupt):
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
