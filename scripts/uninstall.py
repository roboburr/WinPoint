#!/usr/bin/env python3
"""Remove only the marked installation; preserve personal settings and original Win11Shell.

Usage: scripts/uninstall.sh [--files-only] [--keep-session] [--lang nl|en], or after an install
<prefix>/bin/winpoint-uninstall with the same options (it runs the payload's own copy: uninstall.py PAYLOAD [...];
PAYLOAD, <prefix>/share/winp-gnome, names the prefix, so WIN11_INSTALL_PREFIX is needed only without it).
Messages: --lang, else Win11's language (C1).

0.9.1 (Robin, 16-11: one command, one password): not in the WinPoint session itself (sign in to Ubuntu first) unless
--files-only. Every module it needs is loaded before anything goes, then the one root removal comes first:
install-session.py --remove takes the login session's four files and install-system.py's four in one pkexec (only
those that are there; none: no password). A cancelled or wrong password is exit 1 with nothing removed;
--keep-session leaves those eight, --files-only (as before) everything but the user's own files. Then this user's
AccountsService Session goes back to "" (GDM's default) when it is "winpoint", WinPoint's UUID leaves enabled-extensions
and disabled-extensions (GSettings, as host/src/gnome_look.rs), winp-app --gnome-look gives GNOME its own look back
(also after an install inside the normal GNOME session), and the files go; its own running scripts (the wrapper, the
payload with its scripts/) last. One closing line; on a terminal, a hint before it when root files stay.
Without a payload (0.9.0's uninstall.sh removed it and knows nothing of the rest) but with this prefix's own
winpoint-uninstall, only that rest goes: the root files with one password, Session, the two lists and the wrapper.
Without either it is nothingRemoved, as before, with the hint on a terminal when root files are there (a first
install rolled back after its root step); it never removes them then: they may belong to an install in another prefix.
"""
import json
import os
from pathlib import Path
import shutil
import signal
import stat
import subprocess
import sys
import time
import install
from install import MAGIC, MARKER, UUID, BINS, ENTRIES, LEGACY_BINS, LEGACY_ENTRIES, LANGUAGES, absolute_path, language_of_file, set_language
import icon_bundle
import file_portal
try:
    from gi.repository import Gio
except ImportError:
    Gio = None

# i18n: pairs (tools/i18n/check_pairs.py); inline, as these texts appear when something is broken (contracts C3).
T = {
    "nothingRemoved": {"nl": "Niets verwijderd: {payload} bevat geen installatiemarker van dit project.", "en": "Nothing removed: {payload} has no installation marker of this project."},
    "usage": {"nl": "Gebruik: winpoint-uninstall of scripts/uninstall.sh [--files-only] [--keep-session] [--lang nl|en]",
              "en": "Usage: winpoint-uninstall or scripts/uninstall.sh [--files-only] [--keep-session] [--lang nl|en]"},
    # the hint when root files stay (--keep-session, --files-only): sessionHint while GDM's list entry is there, else
    # systemHint; from the payload, which is gone afterwards, {command} is releaseCommand
    "sessionHint": {"nl": "WinPoint staat nog als keuze bij het inloggen. Weghalen: {command}", "en": "WinPoint is still a choice at the login screen. To remove it: {command}"},
    "systemHint": {"nl": "De systeembestanden van WinPoint staan er nog. Weghalen: {command}", "en": "WinPoint’s system files are still installed. To remove them: {command}"},
    "releaseCommand": {"nl": "python3 scripts/install-session.py --remove in de map van een uitgepakte WinPoint-uitgave (0.9.1 of nieuwer), met het wachtwoord van een beheerder",
                       "en": "python3 scripts/install-session.py --remove in the folder of an unpacked WinPoint release (0.9.1 or newer), with an administrator’s password"},
    "insideWinPoint": {"nl": "Je bent nu aangemeld bij WinPoint. Meld je af, kies Ubuntu bij het inloggen (het tandwiel rechtsonder, na je naam) en verwijder WinPoint daar. Er is niets verwijderd.",
                       "en": "You’re signed in to WinPoint now. Sign out, choose Ubuntu at the login screen (the gear at the bottom right, after your name) and remove WinPoint there. Nothing was removed."},
    "rootCancelled": {"nl": "WinPoint is niet verwijderd. Start het verwijderen opnieuw en vul het wachtwoord in, of laat de systeembestanden van WinPoint staan met --keep-session.",
                      "en": "WinPoint was not removed. Run the uninstall again and enter the password, or keep WinPoint’s system files with --keep-session."},
    "removed": {"nl": "WinPoint is verwijderd. Je instellingen en oorspronkelijke Win11Shell zijn behouden.", "en": "WinPoint removed. Your settings and the original Win11Shell were kept."},
    "hyprSourceRemoved": {"nl": "Verwijderd uit {path}: source-regel voor WinPoint.", "en": "Removed WinPoint source line from {path}."},
    "hyprReloaded": {"nl": "Hyprland-balkruimte en configuratie zijn teruggezet.", "en": "Hyprland reserved space and configuration were restored."},
    "omarchyRequested": {"nl": "Omarchy is gevraagd de bureaubladonderdelen opnieuw te starten.",
                         "en": "Omarchy was asked to restart its desktop components."},
    "hyprRelogin": {"nl": "Het bureaublad kon niet volledig worden hersteld. Sla je werk op en meld je af en weer aan.",
                    "en": "The desktop could not be fully restored. Save your work, then sign out and back in."},
}


def t(key, **params):
    pair = T[key]
    return (pair.get(install.LANGUAGE) or pair["nl"]).format_map(params)


def drop_scheme_default(config):
    """install.set_scheme_default's line in $XDG_CONFIG_HOME/mimeapps.list: only the Calendar's own scheme, only when
    it still names our entry; every other line stays as it is. A linked or unreadable file is left alone."""
    path = config/"mimeapps.list"
    if path.is_symlink() or not path.is_file():
        return
    try:
        lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    except (OSError, UnicodeError):
        return
    keys = (install.CALENDAR_SCHEME + "=", install.OLD_CALENDAR_SCHEME + "=")
    own = (install.CALENDAR_DESKTOP, install.CALENDAR_DESKTOP + ";")
    kept = [line for line in lines if not (line.startswith(keys) and line.partition("=")[2].strip() in own)]
    if len(kept) == len(lines):
        return
    temporary = path.with_name(f".mimeapps.list.winp-gnome-{os.getpid()}.tmp")
    try:
        temporary.write_text("".join(kept), encoding="utf-8")
        temporary.chmod(path.stat().st_mode & 0o7777)
        temporary.replace(path)
    except OSError:
        temporary.unlink(missing_ok=True)


def _hypr_source_kind(line, config):
    """Return 'omarchy' or 'hyprland' if line is a Hyprland source directive for WinPoint's own config."""
    stripped = line.strip()
    if not stripped or stripped.startswith("#"):
        return None
    key, sep, value = stripped.partition("=")
    if not sep or key.strip() != "source":
        return None
    raw = value.split("#", 1)[0].strip()
    expanded = raw.replace("$XDG_CONFIG_HOME", str(config)).replace("$HOME", str(Path.home()))
    norm = os.path.normpath(os.path.expanduser(expanded))
    own = {
        os.path.normpath(str(config/"winpoint/omarchy.conf")): "omarchy",
        os.path.normpath(str(config/"winpoint/hyprland.conf")): "hyprland",
        os.path.normpath(str(Path.home()/".config/winpoint/omarchy.conf")): "omarchy",
        os.path.normpath(str(Path.home()/".config/winpoint/hyprland.conf")): "hyprland",
    }
    return own.get(norm)


def drop_managed_block(path, begin, end):
    """Remove a managed marker block (and its trailing newlines) from a text file."""
    if path.is_symlink() or not path.is_file():
        return False
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeError):
        return False
    start = text.find(begin)
    stop = text.find(end, start)
    if start < 0 or stop < 0:
        return False
    stop += len(end)
    while stop < len(text) and text[stop] == "\n":
        stop += 1
    temporary = path.with_name(f".{path.name}.winp-gnome-{os.getpid()}.tmp")
    try:
        temporary.write_text(text[:start] + text[stop:], encoding="utf-8")
        temporary.chmod(path.stat().st_mode & 0o7777)
        temporary.replace(path)
    except OSError:
        temporary.unlink(missing_ok=True)
        return False
    return True


def drop_session_switch(config):
    """Remove WinPoint's session switch block from hypr/hyprland.lua and its Hyprland glass block from gtk-4.0/gtk.css."""
    drop_managed_block(config/"gtk-4.0/gtk.css", "/* >>> win11shell hyprland-glass >>> */", "/* <<< win11shell hyprland-glass <<< */")
    return drop_managed_block(config/"hypr/hyprland.lua", "-- >>> WinPoint session switch", "-- <<< WinPoint session switch")


def drop_hypr_sources(config):
    """Remove only source lines pointing to WinPoint's own Hyprland/Omarchy configs from hypr/hyprland.conf."""
    path = config/"hypr/hyprland.conf"
    if path.is_symlink() or not path.is_file():
        return set()
    try:
        lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    except (OSError, UnicodeError):
        return set()
    kept, removed = [], set()
    for line in lines:
        kind = _hypr_source_kind(line, config)
        if kind:
            removed.add(kind)
        else:
            kept.append(line)
    if not removed:
        return set()
    temporary = path.with_name(f".hyprland.conf.winp-gnome-{os.getpid()}.tmp")
    try:
        temporary.write_text("".join(kept), encoding="utf-8")
        temporary.chmod(path.stat().st_mode & 0o7777)
        temporary.replace(path)
    except OSError:
        temporary.unlink(missing_ok=True)
        return set()
    print(t("hyprSourceRemoved", path=path))
    return removed


def _own_pids_matching(exes):
    own_uid, self_pid, found = os.geteuid(), os.getpid(), []
    proc = Path("/proc")
    if not proc.is_dir():
        return found
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        if pid == self_pid:
            continue
        try:
            if entry.stat().st_uid != own_uid:
                continue
            target = os.readlink(entry/"exe")
        except OSError:
            continue
        if target in exes or (target.endswith(" (deleted)") and target[:-10] in exes):
            found.append(pid)
    return found


def _own_process_comms():
    own_uid, comms = os.geteuid(), set()
    proc = Path("/proc")
    if not proc.is_dir():
        return comms
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            if entry.stat().st_uid != own_uid:
                continue
            comms.add((entry/"comm").read_text(encoding="utf-8").strip())
        except (OSError, UnicodeError):
            continue
    return comms


def stop_winpoint_processes(prefix):
    """Stop this prefix's running winp-panel and winp-shell processes cleanly before clearing Hyprland struts."""
    exes = set()
    for name in ("winp-panel", "winp-shell", "win11-panel", "win11-shell"):
        path = prefix/"bin"/name
        exes.add(str(path))
        try:
            exes.add(os.path.realpath(path))
        except OSError:
            pass
    pids = _own_pids_matching(exes)
    if not pids:
        return
    for pid in pids:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass
    deadline = time.monotonic() + 1.5
    while time.monotonic() < deadline:
        pids = _own_pids_matching(exes)
        if not pids:
            return
        time.sleep(0.05)
    for pid in _own_pids_matching(exes):
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass


def _start_desktop_component(binary):
    """Catch immediate startup errors without waiting for a long-running desktop process."""
    process = subprocess.Popen([str(binary)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        return process.wait(timeout=0.2) == 0
    except subprocess.TimeoutExpired:
        return True


def restore_hyprland_live(removed_sources, had_omarchy_conf, data, prefix):
    """Reset Hyprland reserved struts, reload rules/binds, and restart Omarchy bar/notifications if appropriate."""
    hyprctl = shutil.which("hyprctl")
    plugin = prefix/"lib/winpoint/winpoint-acrylic.so"
    is_lua = False
    restored = bool(hyprctl)
    requested = False

    def command(*args):
        try:
            result = subprocess.run([hyprctl, *args], stdin=subprocess.DEVNULL, capture_output=True,
                                    text=True, timeout=5, check=False)
            return result.returncode == 0 and result.stdout.strip() in ("", "ok")
        except (OSError, ValueError, subprocess.SubprocessError):
            return False

    if hyprctl:
        # Safe mode or --session-off may have already unloaded the plugin.
        if plugin.is_file() and not command("plugin", "unload", str(plugin)):
            try:
                plugins = json.loads(subprocess.run([hyprctl, "-j", "plugin", "list"], stdin=subprocess.DEVNULL,
                                                     capture_output=True, text=True, timeout=5, check=True).stdout)
                restored = isinstance(plugins, list) and all(isinstance(p, dict) and p.get("name") != "winpoint-acrylic"
                                                            for p in plugins)
            except (OSError, ValueError, subprocess.SubprocessError):
                restored = False
        try:
            is_lua = subprocess.run([hyprctl, "eval", "return 1"], stdin=subprocess.DEVNULL, capture_output=True,
                                    text=True, timeout=3, check=False).stdout.strip() == "ok"
        except (OSError, subprocess.SubprocessError):
            pass
        try:
            out = subprocess.run([hyprctl, "-j", "monitors"], stdin=subprocess.DEVNULL, capture_output=True,
                                 text=True, timeout=5, check=True).stdout
            monitors = json.loads(out)
            if not isinstance(monitors, list):
                raise ValueError
            for monitor in monitors:
                name = monitor.get("name") if isinstance(monitor, dict) else None
                if not isinstance(name, str) or not name:
                    restored = False
                elif is_lua:
                    code = f"hl.monitor({{ output = {json.dumps(name)}, reserved = {{ top = 0, bottom = 0, left = 0, right = 0 }} }})"
                    restored &= command("eval", code)
                else:
                    restored &= command("keyword", "monitor", f"{name},addreserved,0,0,0,0")
        except (OSError, ValueError, subprocess.SubprocessError):
            restored = False
        restored &= command("reload")
    omarchy_present = (data/"omarchy").is_dir() or (Path.home()/".local/share/omarchy").is_dir() or Path("/usr/share/omarchy").is_dir()
    if ("omarchy" in removed_sources or had_omarchy_conf) and omarchy_present:
        omarchy_launcher = Path("/usr/share/omarchy/bin/omarchy-launch-shell")
        quickshell = shutil.which("quickshell")
        if omarchy_launcher.is_file() and os.access(omarchy_launcher, os.X_OK):
            qs_running = False
            if quickshell:
                try:
                    qs_out = subprocess.run([quickshell, "list", "-a", "-j"], stdin=subprocess.DEVNULL,
                                            capture_output=True, text=True, timeout=5, check=False).stdout
                    qs_running = "/shell/shell.qml" in qs_out
                except (OSError, subprocess.SubprocessError):
                    pass
            if not qs_running:
                try:
                    if is_lua and hyprctl:
                        restored &= command("dispatch", 'hl.dsp.exec_cmd("omarchy-launch-shell")')
                    else:
                        restored &= _start_desktop_component(omarchy_launcher)
                    requested = True
                except OSError:
                    restored = False
        running = _own_process_comms()
        for tool in ("waybar", "mako"):
            binary = shutil.which(tool)
            if binary and tool not in running:
                try:
                    restored &= _start_desktop_component(binary)
                    requested = True
                except OSError:
                    restored = False
    if not restored:
        print(t("hyprRelogin"))
    else:
        print(t("hyprReloaded"))
        if requested:
            print(t("omarchyRequested"))


def root_hint(session, system):
    """The hint line when root files stay (--keep-session, --files-only, no install of this prefix), or None:
    sessionHint while GDM's list entry is there, else systemHint, naming a script that is still there afterwards:
    this folder's install-session.py, or from the payload (gone by then) that of a release (releaseCommand);
    install-session.py --remove takes all eight."""
    left = session.removable(system)
    if not left:
        return None
    command = t("releaseCommand") if from_payload else \
        "python3 " + str(Path(__file__).resolve().with_name("install-session.py")) + " --remove"
    return t("sessionHint", command=command) if session.MARKER in left else t("systemHint", command=command)


def closing(session, system):
    """The hint on a terminal (root_hint), then the one closing line."""
    hint = root_hint(session, system)
    if hint and sys.stdout.isatty():
        print(hint)
    print(t("removed"))


arguments, explicit, index = [], None, 1
while index < len(sys.argv):
    argument = sys.argv[index]
    if argument == "--lang" or argument.startswith("--lang="):
        if argument == "--lang":
            index += 1
            value = sys.argv[index] if index < len(sys.argv) else ""
        else:
            value = argument.split("=", 1)[1]
        explicit = value.strip().lower()
        if explicit not in LANGUAGES:
            print(install.t("badLang", "nl", lang=value) + "\n" + install.t("badLang", "en", lang=value), file=sys.stderr)
            raise SystemExit(2)
        set_language(explicit)
    else:
        arguments.append(argument)
    index += 1
# The tree these scripts belong to: PAYLOAD from winpoint-uninstall (install.uninstaller_text), else this file's own
given = Path(arguments.pop(0)) if arguments and arguments[0].startswith("/") else None
tree = given or Path(__file__).resolve().parents[1]
# PAYLOAD is <prefix>/share/winp-gnome: the wrapper finds its own install without WIN11_INSTALL_PREFIX, also in
# another prefix (by hand, or WinPoint's updater, which passes that variable only for a prefix other than ~/.local)
if given is not None and given.parts[-2:] in (("share", "winp-gnome"), ("share", install.OLD_ROOT)):
    prefix = absolute_path(str(given.parent.parent), install.t("labelPrefix"))
else:
    prefix = absolute_path(os.environ.get("WIN11_INSTALL_PREFIX", str(Path.home()/".local")), install.t("labelPrefix"))
data = absolute_path(os.environ.get("XDG_DATA_HOME", str(Path.home()/".local/share")), "XDG_DATA_HOME")
config = absolute_path(os.environ.get("XDG_CONFIG_HOME", str(Path.home()/".config")), "XDG_CONFIG_HOME")
cache = install.cache_home()
payload = prefix/"share/winp-gnome"
legacy = payload.with_name(install.OLD_ROOT)
if not os.path.lexists(payload) and install.owned(legacy):
    payload = legacy
set_language(explicit or language_of_file(config/payload.name/"settings.json"))
if not set(arguments) <= {"--files-only", "--keep-session"} or len(arguments) != len(set(arguments)):
    raise SystemExit(t("usage"))
files_only = "--files-only" in arguments
from_payload = os.path.realpath(tree) == os.path.realpath(payload)
# 0.9.1: not from inside the GNOME WinPoint session (XDG_CURRENT_DESKTOP WinPoint:GNOME, install-session.py);
# Hyprland/Omarchy can uninstall live, and --files-only touches nothing of the session
in_hyprland = bool(os.environ.get("HYPRLAND_INSTANCE_SIGNATURE"))
if not files_only and not in_hyprland and "winpoint" in os.environ.get("XDG_CURRENT_DESKTOP", "").lower().split(":"):
    raise SystemExit(t("insideWinPoint"))
# D-G74: an uninstall (or an install) stopped halfway may have left no payload but an own old copy next to it and
# its Transaction and stage folders: install.repair, inside the lock as in install.py, puts a lone own old copy back
# in the payload's place (removed below like any payload) and removes the folders, so running it again finishes it.
if not os.path.lexists(payload) and payload.parent.is_dir():
    install.lock_share(payload.parent)
    install.repair(payload, prefix)
# 0.9.1: what 0.9.0's uninstall.sh leaves of a 0.9.1 install: no payload, this prefix's own wrapper (module docstring)
wrapper = prefix/"bin"/install.UNINSTALLER
rest_only = not os.path.lexists(payload) and install.own_uninstaller(wrapper)
if not rest_only and not install.owned(payload):
    if not os.path.lexists(payload):
        hint = root_hint(install.session_script(), install.system_root())
        if hint and sys.stdout.isatty():
            print(hint)
    raise SystemExit(t("nothingRemoved", payload=payload))
# D-G74: not while an install runs (install.py's flock on the payload's parent, or on its nearest folder before a
# first install made it; busy, nothing removed)
install.lock_share(payload.parent)
# 0.9.1: everything this needs is loaded now (it may run from the payload it removes): install-session.py too
session = install.session_script()
system = install.system_root()
# Stop WinPoint's live Hyprland panel/shell/bridge before resetting struts and removing binaries
if not files_only and in_hyprland:
    stop_winpoint_processes(prefix)
# the one root removal first (install-session.py --remove: the eight root files that are there, one password)
if not files_only and "--keep-session" not in arguments and session.removable(system):
    removal = subprocess.run([sys.executable, "-E", "-s", "-B", str(Path(__file__).resolve().with_name("install-session.py")),
                              "--remove", "--lang", install.LANGUAGE])
    if removal.returncode != 0:
        raise SystemExit(t("rootCancelled"))
has_gnome_shell = Path(install.GNOME_SHELL).is_file()
# AccountsService: GDM's default again instead of the WinPoint session (install.py preselected it)
if not files_only and has_gnome_shell:
    account = install.accounts_user()
    if account and install.accounts_session(account) == "winpoint":
        install.busctl("call", install.ACCOUNTS[0], account, install.ACCOUNTS_USER, "SetSession", "s", "")
# the extension off in every session: its UUID out of both lists (what gnome-extensions disable did, without a
# running GNOME Shell's D-Bus service and without leaving it in disabled-extensions)
if not files_only and has_gnome_shell:
    install.drop_uuid(("enabled-extensions", "disabled-extensions"))
# without a payload that was all, but the wrapper of this prefix (it names a release's uninstall.sh)
if rest_only:
    removed_sources = drop_hypr_sources(config) if not files_only else set()
    if not files_only:
        drop_session_switch(config)
    if not files_only and in_hyprland:
        restore_hyprland_live(removed_sources, False, data, prefix)

    plugin = prefix/"lib/winpoint/winpoint-acrylic.so"
    if plugin.is_file() and not plugin.is_symlink():
        plugin.unlink()
    if install.own_uninstaller(wrapper):
        wrapper.unlink()
    closing(session, system)
    raise SystemExit(0)
# GNOME's own look back (host/src/gnome_look.rs: only keys that still hold WinPoint's value, only its own CSS blocks),
# while winp-app is still there: for WinPoint's own login session and for an install inside the normal GNOME session
# (--no-session, 0.9.0's mode: no GnomeLook entry, and the extension ran there), after the UUID left
# enabled-extensions, so an extension running in this session no longer writes its values
app = prefix/"bin"/("win11-app" if payload == legacy else "winp-app")
if not files_only and (has_gnome_shell or not in_hyprland) and app.is_file() and not app.is_symlink():
    subprocess.run([str(app), "--gnome-look"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
# A previous Shell crash or an unavailable extension service can leave the owned
# logout value behind. Recover before removing the extension's local schema.
extension = data/"gnome-shell/extensions"/(install.OLD_UUID if payload == legacy else UUID)
schema_dir = extension/"schemas"
schema = None
if Gio and (schema_dir/"gschemas.compiled").is_file():
    source = Gio.SettingsSchemaSource.new_from_directory(str(schema_dir), Gio.SettingsSchemaSource.get_default(), False)
    schema = source.lookup("org.gnome.shell.extensions.win11-gnome", False)
    if schema:
        settings = Gio.Settings.new_full(schema, None, None)
        raw = settings.get_string("logout-restore")
        if raw:
            try:
                saved = json.loads(raw)
                owned, user = saved["owned"], saved["user"]
                valid = lambda value: isinstance(value, list) and len(value) <= 100 and all(isinstance(item, str) and len(item) <= 2048 for item in value)
                if valid(owned) and (user is None or valid(user)):
                    media = Gio.Settings.new("org.gnome.settings-daemon.plugins.media-keys")
                    if list(media.get_strv("logout")) == owned:
                        if user is None:
                            media.reset("logout")
                        else:
                            media.set_strv("logout", user)
                    settings.reset("logout-restore")
                    Gio.Settings.sync()
            except (KeyError, TypeError, ValueError):
                pass
# Recover only Alt+Tab entries still equal to this extension's temporary value.
if schema and schema.has_key("task-view-restore"):
    raw = settings.get_string("task-view-restore")
    if raw:
        try:
            saved = json.loads(raw)
            wm = Gio.Settings.new("org.gnome.desktop.wm.keybindings")
            keys = wm.props.settings_schema.list_keys()
            for key, entry in saved.items():
                owned, user = entry["owned"], entry["user"]
                valid = lambda value: isinstance(value, list) and len(value) <= 100 and all(isinstance(item, str) and len(item) <= 2048 for item in value)
                if key in keys and valid(owned) and (user is None or valid(user)) and list(wm.get_strv(key)) == owned:
                    if user is None:
                        wm.reset(key)
                    else:
                        wm.set_strv(key, user)
            settings.reset("task-view-restore")
            Gio.Settings.sync()
        except (AttributeError, KeyError, TypeError, ValueError):
            pass
# The accelerators WinPoint's shortcuts held since 1.0.12 (Win+A, Win+S, Win+1…9, Alt/Win+Tab, Ctrl+Alt+Delete …):
# shortcutBridge.js held-restore, {"schema/key": {user, owned}}. Only keys still equal to what the extension left.
HELD_SCHEMAS = ("org.gnome.desktop.wm.keybindings", "org.gnome.shell.keybindings", "org.gnome.mutter.keybindings",
                "org.gnome.mutter.wayland.keybindings", "org.gnome.settings-daemon.plugins.media-keys")
if schema and schema.has_key("held-restore"):
    raw = settings.get_string("held-restore")
    if raw:
        try:
            valid = lambda value: isinstance(value, list) and len(value) <= 100 and all(isinstance(item, str) and len(item) <= 2048 for item in value)
            system = Gio.SettingsSchemaSource.get_default()
            for name, entry in json.loads(raw).items():
                schema_id, _, key = name.rpartition("/")
                target_schema = system.lookup(schema_id, True) if schema_id in HELD_SCHEMAS and system else None
                if not target_schema or not target_schema.has_key(key):
                    continue
                owned, user = entry["owned"], entry["user"]
                target = Gio.Settings.new(schema_id)
                if valid(owned) and (user is None or valid(user)) and list(target.get_strv(key)) == owned:
                    if user is None:
                        target.reset(key)
                    else:
                        target.set_strv(key, user)
            settings.reset("held-restore")
            Gio.Settings.sync()
        except (AttributeError, KeyError, TypeError, ValueError):
            pass
icon_bundle.unregister_aliases(payload, data)
file_portal.unregister(payload, prefix, data, config)
removed_sources = drop_hypr_sources(config) if not files_only else set()
if not files_only:
    drop_session_switch(config)
had_omarchy_conf = (config/"winpoint/omarchy.conf").is_file()
installed_bins = install.OLD_BINS if payload == legacy else BINS
for binary in (*installed_bins, *LEGACY_BINS, "winpoint-hyprland"):  # D-G70: WebKit Start and desktop as well
    (prefix/"bin"/binary).unlink(missing_ok=True)
for name in ("hyprland.conf", "omarchy.conf", "omarchy.lua", "session.lua", "session", "acrylic.lua",
             "acrylic.sha256", "acrylic-safe-mode", "acrylic-disabled", "acrylic-loading", "acrylic-attempt",
             "acrylic-rebuild.log", "acrylic-disabled.tmp", "acrylic-loading.tmp"):
    (config/"winpoint"/name).unlink(missing_ok=True)
try:
    (config/"winpoint").rmdir()
except OSError:
    pass
install.remove_new_copies(prefix)       # what a killed install left of them and of the wrapper
startup = data/"applications"/install.HYPRLAND_STARTUP
if install.own_startup_entry(startup):
    startup.unlink()
for name in (*ENTRIES, *LEGACY_ENTRIES):
    (data/"applications"/f"io.github.win11shell.{name}.desktop").unlink(missing_ok=True)
drop_scheme_default(config)
# GW7: the post-upgrade check's autostart entry (install.py AUTOSTART) and the GNOME look's (GNOME_LOOK); every other
# autostart entry stays
for name in (install.AUTOSTART, install.GNOME_LOOK):
    autostart = config/"autostart"/name
    if autostart.is_symlink() or autostart.is_file():
        autostart.unlink()
# Every top-level file of the own extension folder. A file that this version does not ship (the listing of
# extension/ next to this script, minus the schemas, contracts C7) and that 3b898e6 did not remove either is
# named as it goes (ge1c-review m3: nothing goes without a trace). From the payload (winpoint-uninstall), which has no
# extension/, the installed folder is that listing.
SHIPPED = {"extension.js", "panelBridge.js", "shortcutBridge.js", "desktopBridge.js", "notificationsBridge.js",
           "frostedBridge.js", "cloneBridge.js", "metadata.json", "stylesheet.css", "start.svg"}
own_tree = extension if from_payload else tree/"extension"
if own_tree.is_dir():
    SHIPPED |= {entry.name for entry in own_tree.iterdir() if entry.is_file()}
if extension.is_dir() and not extension.is_symlink():
    for entry in sorted(extension.iterdir()):
        if entry.is_file() and not entry.is_symlink():
            entry.unlink()
            if entry.name not in SHIPPED:
                print(install.t("staleRemoved", path=entry))
if not extension.is_symlink() and not schema_dir.is_symlink():
    for name in ("org.gnome.shell.extensions.winp-gnome.gschema.xml",
                 "org.gnome.shell.extensions.win11-gnome.gschema.xml", "gschemas.compiled"):
        (schema_dir/name).unlink(missing_ok=True)
try:
    (extension/"schemas").rmdir()
except OSError:
    pass
try:
    extension.rmdir()
except OSError:
    pass
# The WebKit apps' storage of an earlier version (install.remove_webkit_state, its exact list); also with --files-only
install.remove_webkit_state(data, cache, install.runtime_dir(cache))
# D-G74a: WinPoint's update check (last result, owner lock, the update's download); also with --files-only, and not
# while job.json says an update's installer still runs (D-G74)
install.remove_winpoint_cache(cache)
install.remove_source_build_cache(cache)
install.rescue_calendar(payload, data)
# its own running scripts last: the wrapper (only ours), then the payload with its scripts/, renamed aside first
# (D-G74), as everywhere: a Ctrl+C or a closed terminal halfway leaves a Transaction folder, which the next install or
# uninstall removes, and never a payload without its marker that every installer refuses (notOwned)
if install.own_uninstaller(wrapper):
    wrapper.unlink()
install.discard(payload)
# D-G74: what a killed install left next to the payload (its old payload, stage and Transaction folders, all ours)
previous = payload.with_name(install.PREVIOUS)
if install.own_entry(previous, stat.S_ISDIR) and install.owned(previous):
    install.discard(previous)
for leftover in install.leftovers(payload.parent):
    shutil.rmtree(leftover, ignore_errors=True)
if shutil.which("update-desktop-database") and (data/"applications").is_dir():
    subprocess.run(["update-desktop-database", str(data/"applications")], check=True)
if not files_only and in_hyprland:
    restore_hyprland_live(removed_sources, had_omarchy_conf, data, prefix)
plugin = prefix/"lib/winpoint/winpoint-acrylic.so"
if plugin.is_file() and not plugin.is_symlink():
    plugin.unlink()
# The root files stay with --keep-session or --files-only (or when they were installed by hand meanwhile): one hint
# line on a terminal (root_hint), then the closing line.
closing(session, system)
