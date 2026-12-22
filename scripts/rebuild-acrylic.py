#!/usr/bin/env python3
"""Background recovery of Acrylic. No package changes, compositor restart or live plugin load."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess as sp
import tempfile


class AcrylicError(ValueError):
    """Keep the original technical exception available and translate it when writing the log."""
    def __init__(self, nl, en):
        super().__init__(en)
        self.nl = nl

    def localized(self, en):
        return str(self) if en else self.nl


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read(path):
    try:
        return path.read_text(encoding="utf-8").strip()
    except FileNotFoundError:
        return ""


def atomic_text(path, value):
    with tempfile.TemporaryDirectory(dir=path.parent, prefix=".acrylic-") as work:
        staged = Path(work) / path.name
        staged.write_text(value + "\n", encoding="utf-8")
        os.replace(staged, path)


def notify(message):
    # WinPoint's notification server may still be starting at login.
    for argv in (["/usr/bin/notify-send", "-a", "WinPoint", "-t", "14000", "--", "WinPoint · Acrylic", message],
                 ["/usr/bin/hyprctl", "notify", "1", "14000", "rgb(0078d4)", "WinPoint · " + message]):
        try:
            if sp.run(argv, stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL, timeout=5).returncode == 0:
                return
        except (OSError, sp.TimeoutExpired):
            pass


def compositor(pid):
    """Do not pair a live, deleted executable with headers of a later package."""
    proc = Path("/proc") / str(pid)
    if pid <= 1 or proc.stat().st_uid != os.getuid():
        raise AcrylicError("Onverwachte eigenaar of proces-ID van Hyprland", "Unexpected compositor owner or PID")
    installed = Path("/usr/bin/Hyprland")
    if not installed.is_file():
        installed = Path("/usr/bin/hyprland")
    return digest(proc / "exe"), digest(installed)


def run(argv, log, timeout=30, capture=False):
    # Use the system SDK. Do not inherit compiler commands or CMake toolchain overrides.
    print("+", *argv, file=log, flush=True)
    env = {"HOME": str(Path.home()), "PATH": "/usr/bin:/bin", "LC_ALL": "C"}
    with sp.Popen(argv, stdin=sp.DEVNULL, stdout=sp.PIPE if capture else log, stderr=log,
                  env=env, text=True, errors="replace", start_new_session=True) as proc:
        try:
            output, _ = proc.communicate(timeout=timeout)
        except sp.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            raise
        if proc.returncode:
            raise sp.CalledProcessError(proc.returncode, argv)
        return output


def build(src, work, log):
    if not (src / "CMakeLists.txt").is_file() or src.is_symlink():
        raise FileNotFoundError(src)
    if any(not p.is_file() or p.is_symlink() for p in src.iterdir()):
        raise AcrylicError("Onverwachte bestanden in de bronmap van Acrylic", "Unexpected Acrylic source tree")
    run(["pkg-config", "--exists", "--print-errors", "hyprland >= 0.57", "pangocairo", "libeis-1.0"], log)
    run(["cmake", "-S", src, "-B", work], log, 90)
    run(["cmake", "--build", work, "--target", "winpoint-acrylic", "--parallel", "1"], log, 600)
    return work / "winpoint-acrylic.so"


def verify(plugin, log):
    if plugin.is_symlink() or not plugin.is_file():
        raise AcrylicError("De gebouwde plug-in ontbreekt of is een koppeling", "Missing or linked build artifact")
    with plugin.open("rb") as stream:
        header = stream.read(64)
    architecture = os.uname().machine
    machine = {"x86_64": 62, "aarch64": 183}.get(architecture)
    if (machine is None or len(header) != 64 or header[:6] != b"\x7fELF\x02\x01"
            or header[16:18] != b"\x03\x00" or int.from_bytes(header[18:20], "little") != machine):
        raise AcrylicError(f"Een ELF-bibliotheek voor {architecture} werd verwacht",
                           f"Expected a native {architecture} ELF shared object")
    symbols = run(["nm", "-D", "--defined-only", plugin], log, capture=True)
    for symbol in ("pluginInit", "pluginExit", "pluginAPIVersion"):
        if not re.search(r"^[0-9a-fA-F]+ [TW] " + symbol + "$", symbols, re.M):
            raise AcrylicError(f"De functie {symbol} ontbreekt in de plug-in", f"Missing export {symbol}")
    libraries = run(["ldd", plugin], log, capture=True)
    print(libraries, file=log)
    if "not found" in libraries:
        raise AcrylicError("Niet alle benodigde bibliotheken zijn gevonden", "Unresolved dependencies")
    return digest(plugin)


def publish(candidate, plugin, cfg, fingerprint, ready, instance):
    """Stage both files on their own filesystems, keeping the auto block until the last rename."""
    with tempfile.TemporaryDirectory(dir=cfg, prefix=".acrylic-") as tmp:
        stage = Path(tmp)
        updates = [(candidate, plugin)]
        for name, text in [("acrylic.sha256", fingerprint), ("acrylic-attempt", ready),
                           ("acrylic-disabled", "retry " + instance)]:
            (stage / name).write_text(text + "\n", encoding="utf-8")
            updates.append((stage / name, cfg / name))
        previous = []
        try:
            for new, target in updates:
                backup = new.with_name(new.name + ".bak")
                if os.path.lexists(target):
                    if target.is_symlink() or not target.is_file() or target.stat().st_uid != os.getuid():
                        raise AcrylicError(f"Onveilig doelpad {target}", f"Unsafe destination {target}")
                    os.link(target, backup)
                else:
                    backup = None
                os.replace(new, target)
                previous.append((target, backup))
        except BaseException:
            for target, backup in reversed(previous):
                if backup is None:
                    target.unlink(missing_ok=True)
                else:
                    os.replace(backup, target)
            raise


def english(cfg):
    try:
        return json.loads(read(cfg.parent / "win11-gnome/settings.json")).get("language") == "en"
    except (OSError, ValueError, AttributeError):
        return False


def recover(payload, cfg, plugin, pid, instance):
    """Use install.py's exclusive share-directory lock, also held by uninstall.py."""
    fd = os.open(payload.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return 0
        return locked(payload, cfg, plugin, pid, instance)
    finally:
        os.close(fd)


def locked(payload, cfg, plugin, pid, instance):
    en = english(cfg)

    def tr(nl, english_text):
        return english_text if en else nl

    def allowed():
        return (not os.path.lexists(cfg / "acrylic-safe-mode") and not os.path.lexists(cfg / "acrylic-loading")
                and read(cfg / "acrylic-disabled").startswith("auto "))

    if not allowed():
        return 0
    reason = read(cfg / "acrylic-disabled")
    old_pair = read(cfg / "acrylic.sha256")
    attempt = cfg / "acrylic-attempt"
    logfile = cfg / "acrylic-rebuild.log"
    current, installed = compositor(pid)
    version = read(payload / "VERSION") or digest(payload / "hyprland/acrylic-plugin/main.cpp")
    key = version + " " + current
    last = read(attempt)
    if last == key + "\nfailed":
        return 0
    if installed != current:
        # Keep the new build eligible on next login. Never let a stale session
        # overwrite the record for a newer session.
        if not last.startswith(version + " " + installed) and last != key + "\nwaiting":
            atomic_text(attempt, key + "\nwaiting")
            notify(tr("Hyprland is bijgewerkt. WinPoint gebruikt gewone blur en controleert Acrylic bij de volgende aanmelding.",
                      "Hyprland has been updated. WinPoint is using standard blur and will check Acrylic at next sign-in."))
        return 0

    repeat = last in (key + "\nready", key + "\nbuilding")
    flags = os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_APPEND | os.O_NONBLOCK
    with os.fdopen(os.open(logfile, flags, 0o600), "w", encoding="utf-8") as log:
        entry = os.fstat(log.fileno())
        if not stat.S_ISREG(entry.st_mode) or entry.st_nlink != 1 or entry.st_uid != os.getuid():
            raise AcrylicError("Het logbestand van Acrylic is onveilig", "Unsafe Acrylic log file")
        if not repeat:
            os.ftruncate(log.fileno(), 0)
        print(tr("WinPoint-versie", "WinPoint version"), version, "Hyprland", current, reason, file=log, flush=True)
        if repeat:
            detail = tr("De vorige herstelpoging is onderbroken of Hyprland kon de nieuwe plug-in niet laden.",
                        "The previous repair was interrupted or Hyprland could not load the rebuilt plugin.")
        else:
            atomic_text(attempt, key + "\nbuilding")
            changed = old_pair.split(" ")[0] != current and re.match(r"[a-f0-9]{64} ", old_pair)
            message = tr("WinPoint bouwt Acrylic opnieuw. Intussen blijft gewone blur actief.",
                         "WinPoint is rebuilding Acrylic. Standard blur stays active in the meantime.")
            if changed:
                message = tr("Hyprland is gewijzigd. ", "Hyprland has changed. ") + message
            notify(message)
            detail = tr("Het lokaal bouwen van Acrylic is mislukt.", "The local Acrylic build failed.")
            try:
                plugin.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
                if plugin.parent.is_symlink() or plugin.parent.stat().st_uid != os.getuid():
                    raise AcrylicError("De doelmap voor Acrylic is onveilig", "Unsafe Acrylic target directory")
                with tempfile.TemporaryDirectory(dir=plugin.parent, prefix=".acrylic-") as tmp:
                    built = build(payload / "hyprland/acrylic-plugin", Path(tmp), log)
                    sha = verify(built, log)
                    built.chmod(0o755)
                    if compositor(pid) != (current, current):
                        raise AcrylicError("Hyprland is tijdens het bouwen gewijzigd", "Hyprland changed during build")
                    if not allowed() or read(cfg / "acrylic-disabled") != reason or read(cfg / "acrylic.sha256") != old_pair:
                        print(tr("De situatie is tijdens het herstel gewijzigd. De nieuwe plug-in wordt overgeslagen.",
                                 "State changed during repair, discarding candidate."), file=log)
                        return 0
                    publish(built, plugin, cfg, current + " " + sha, key + "\nready", instance)
            except (OSError, ValueError, sp.SubprocessError) as error:
                print(error.localized(en) if isinstance(error, AcrylicError) else repr(error), file=log)
                if isinstance(error, FileNotFoundError) or (isinstance(error, sp.CalledProcessError) and error.cmd[0] == "pkg-config"):
                    detail = tr("Er ontbreken bouwbestanden of hulpmiddelen voor Acrylic.",
                                "Acrylic build tools or development files are missing.")
            else:
                message = tr("Acrylic is opnieuw gebouwd. WinPoint probeert de plug-in bij de volgende aanmelding.",
                             "Acrylic was rebuilt. WinPoint will try the plugin at your next sign-in.")
                print(message, file=log)
                notify(message)
                return 0
        atomic_text(attempt, key + "\nfailed")
        message = detail + tr(" WinPoint blijft gewone blur gebruiken. Je kunt wachten op de volgende WinPoint-update voor een compatibele plug-in.",
                              " WinPoint will keep using standard blur. You can wait for the next WinPoint update for a compatible plugin.")
        print(message, file=log)
        notify(message + "\n" + str(logfile))
        return 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--plugin", type=Path, required=True)
    parser.add_argument("--pid", type=int, required=True)
    args = parser.parse_args()
    instance = os.environ.get("HYPRLAND_INSTANCE_SIGNATURE", "")
    if os.geteuid() == 0 or not re.fullmatch(r"[a-zA-Z0-9_.-]+", instance):
        return 1
    os.umask(0o077)
    try:
        os.nice(10)
        return recover(Path(__file__).resolve().parent.parent, args.config, args.plugin, args.pid, instance)
    except (OSError, ValueError) as exc:
        print(exc.localized(english(args.config)) if isinstance(exc, AcrylicError) else exc)
        notify("WinPoint will keep using standard blur. You can wait for the next WinPoint update for a compatible plugin."
               if english(args.config) else
               "WinPoint blijft gewone blur gebruiken. Je kunt wachten op de volgende WinPoint-update voor een compatibele plug-in.")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
