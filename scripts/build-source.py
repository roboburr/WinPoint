#!/usr/bin/env python3
"""Compile a source release as the signed-in user, reusing Cargo's local build cache."""

import argparse
import filecmp
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

import build_arch
import install


CANCELLED = False
MIN_RUST = (1, 92)
LOCAL_RELEASE_LTO = "off"
LIBRARIES = (
    ("glib-2.0 >= 2.70", "libglib2.0-dev", "glib2"),
    ("gio-2.0", "libglib2.0-dev", "glib2"),
    ("gdk-pixbuf-2.0", "libgdk-pixbuf-2.0-dev", "gdk-pixbuf2"),
    ("gtk4 >= 4.22", "libgtk-4-dev", "gtk4"),
    ("webkitgtk-6.0", "libwebkitgtk-6.0-dev", "webkitgtk-6.0"),   # winp-shell: Start's Web tab
)
SOURCE_FILES = ("Cargo.toml", "Cargo.lock", "host", "native", "extension", "scripts/build.sh")
IGNORED = {"target", ".git", "__pycache__", "prebuilt"}
LANG = "nl"


class BuildError(Exception):
    pass


class Cancelled(Exception):
    pass


def localized(nl: str, en: str) -> str:
    return en if LANG == "en" else nl


def notice(nl: str, en: str) -> None:
    prefix = "WINPOINT_NOTICE " if os.environ.get("WINPOINT_SETUP_GUI") == "1" else ""
    print(prefix + localized(nl, en), flush=True)


def cancel_signal(_number, _frame):
    global CANCELLED
    CANCELLED = True


def check_cancelled() -> None:
    sentinel = os.environ.get("WINPOINT_SETUP_CANCEL_FILE")
    if CANCELLED or (sentinel and Path(sentinel).is_absolute() and Path(sentinel).exists()):
        raise Cancelled


def command(args, *, env=None, cwd=None, quiet=False) -> int:
    """Cancel the compiler and any children together, before publishing any results."""
    check_cancelled()
    with subprocess.Popen(args, env=env, cwd=cwd, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL if quiet else None,
                          stderr=subprocess.DEVNULL if quiet else None, start_new_session=True) as child:
        try:
            while child.poll() is None:
                check_cancelled()
                time.sleep(0.2)
            check_cancelled()
            return child.returncode
        except Cancelled:
            try:
                os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                child.wait(timeout=3)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait()
            raise


def output(args, *, env=None) -> str:
    return subprocess.check_output(args, env=env, text=True, stderr=subprocess.DEVNULL, timeout=30).strip()


def rust_ready(env: dict | None = None) -> bool:
    try:
        for name in ("rustc", "cargo"):
            version = re.match(name + r" (\d+)\.(\d+)", output([name, "--version"], env=env))
            if not version or (int(version[1]), int(version[2])) < MIN_RUST:
                return False
        return True
    except (OSError, subprocess.SubprocessError):
        return False


def find_user_rust() -> None:
    """A desktop launch may lack the user's shell PATH. Reuse an existing Rust installation."""
    if rust_ready():
        return
    directory = Path.home()/".cargo/bin"
    uid = os.getuid()
    try:
        info = directory.lstat()
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != uid:
            return
        for name in ("rustc", "cargo"):
            tool = directory/name
            info = tool.stat()  # rustup often installs symlinks or hard links to its executable
            if (tool.lstat().st_uid != uid or info.st_uid != uid or not stat.S_ISREG(info.st_mode)
                    or not os.access(tool, os.X_OK)):
                return
    except OSError:
        return
    path = str(directory) + os.pathsep + os.environ.get("PATH", os.defpath)
    if rust_ready(dict(os.environ, PATH=path, RUSTUP_AUTO_INSTALL="0")):
        os.environ["PATH"] = path


def missing_packages(arch: bool) -> set[str]:
    packages = {package for _, package in install.missing_runtime_tools(arch)}
    # libarchive is dynamically loaded by the host. Only its runtime is needed.
    runtime = install.ARCH_PACKAGES if arch else install.PACKAGES
    known = install.known_libraries()
    packages.update(runtime[name] for name in install.DLOPENED if name not in known and name in runtime)
    if not rust_ready():
        packages.update(("rust",) if arch else ("rustc", "cargo"))
    if not shutil.which("cc"):
        packages.add("gcc")
    if not shutil.which("make"):
        packages.add("make")
    if not arch and not Path("/usr/include/stdlib.h").is_file():
        packages.add("libc6-dev")
    pkg_config = shutil.which("pkg-config")
    if not pkg_config:
        packages.add("pkgconf" if arch else "pkg-config")
    for requirement, ubuntu, arch_pkg in LIBRARIES:
        if not pkg_config or subprocess.run([pkg_config, "--exists", requirement], check=False).returncode:
            packages.add(arch_pkg if arch else ubuntu)
    return packages


SUDO = "/usr/bin/sudo"
# Runs in the terminal: remember the shell's pid, ask sudo, then leave the exit code for the build.
TERMINAL_SCRIPT = r"""status=$1; message=$2; failed=$3; sudo=$4; shift 4
echo $$ > "$status.pid"
printf '%s\n\n' "$message"
"$sudo" -- "$@"
code=$?
echo $code > "$status.tmp" && mv -f "$status.tmp" "$status"
if [ $code -ne 0 ]; then printf '\n%s' "$failed"; read -r _; fi
"""


def terminal_launcher() -> list[str] | None:
    for launcher in (["/usr/bin/xdg-terminal-exec", "--"], ["/usr/bin/x-terminal-emulator", "-e"]):
        if os.access(launcher[0], os.X_OK):
            return launcher
    return None


def exit_code(status: Path) -> int:
    text = status.read_text().strip()
    return int(text) if text.isdigit() else 1


def ask_in_terminal(args: list[str], names: str) -> int | None:
    """Ask for the password in a terminal, as sudo does, when the session has no password prompt.

    A WinPoint session before 1.0.5 on Hyprland has no polkit agent, so pkexec cannot ask; the
    update then opens the default terminal. Returns sudo's exit code, or None when no terminal
    opened or it was closed before sudo finished."""
    launcher = terminal_launcher()
    if not launcher:
        return None
    folder = Path(tempfile.mkdtemp(prefix="winpoint-packages-", dir=os.environ.get("XDG_RUNTIME_DIR") or None))
    status = folder/"status"
    message = localized(f"WinPoint installeert de bouwpakketten voor de update: {names}.\nTyp je wachtwoord en druk op Enter.",
                        f"WinPoint is installing the build packages for the update: {names}.\nType your password and press Enter.")
    failed = localized("Installeren is mislukt. Druk op Enter om dit venster te sluiten.",
                       "Installation failed. Press Enter to close this window.")
    try:
        launched = subprocess.Popen([*launcher, "/bin/sh", "-c", TERMINAL_SCRIPT, "sh", str(status), message, failed, SUDO, *args],
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                    start_new_session=True)
        notice("Er is geen wachtwoordvenster, dus WinPoint vraagt je wachtwoord in een terminalvenster.",
               "There is no password prompt, so WinPoint asks for your password in a terminal window.")
        opened = time.monotonic()
        while True:
            check_cancelled()
            launched.poll()  # reap the launcher, which can be the shell itself
            if status.exists():
                return exit_code(status)
            pid = folder/"status.pid"
            if pid.exists():
                try:
                    os.kill(int(pid.read_text().strip() or 0), 0)
                except (ValueError, ProcessLookupError):
                    return exit_code(status) if status.exists() else None
                except PermissionError:
                    pass
            elif time.monotonic() - opened > 60:
                return None
            time.sleep(0.5)
    finally:
        shutil.rmtree(folder, ignore_errors=True)


def ensure_dependencies(allow_install: bool) -> None:
    arch = install.is_arch_system()
    packages = missing_packages(arch)
    if not packages:
        return
    names = ", ".join(sorted(packages))
    if not allow_install:
        raise BuildError(localized(f"Bouwpakketten ontbreken: {names}. Open de WinPoint-installer om ze te installeren.",
                                   f"Build packages are missing: {names}. Open the WinPoint installer to install them."))
    terminal = sys.stdin.isatty() and os.environ.get("WINPOINT_SETUP_GUI") != "1"
    auth = ["/usr/bin/sudo", "--"] if terminal and os.access("/usr/bin/sudo", os.X_OK) else ["/usr/bin/pkexec", "--disable-internal-agent"]
    if not os.access(auth[0], os.X_OK):
        raise BuildError(localized(f"Kan geen toestemming vragen om bouwpakketten te installeren ({names}). Gebruik de systeem-pakketbeheerder.",
                                   f"Cannot request permission to install build packages ({names}). Use your system package manager."))
    package_env = os.environ.copy()
    package_env.pop("APT_CONFIG", None)
    package_env.update(LC_ALL="C", PATH="/usr/sbin:/usr/bin:/sbin:/bin")
    upgrades = []
    if arch and os.access("/usr/bin/pacman", os.X_OK):
        installed = set(output(["/usr/bin/pacman", "-Qq"], env=package_env).splitlines())
        packages -= installed
        sync = ["/usr/bin/pacman", "-S", "--needed", "--ignore", "hyprland", "--noconfirm"]
        if packages:
            proposed = set(output([*sync, "--print", "--print-format", "%n", *sorted(packages)], env=package_env).splitlines())
            if not proposed or proposed & installed:
                raise BuildError(localized("Omarchy moet eerst worden bijgewerkt via de systeemupdater om de bouwpakketten veilig te installeren.",
                                           "Update Omarchy with its system updater first to install the build packages safely."))
        args = [*sync, *sorted(packages)]
    elif os.access("/usr/bin/apt-get", os.X_OK):
        # A fresh Ubuntu ISO can need a newer version of an installed dependency.
        # Allow only the package manager's necessary dependency upgrades, forbid removals,
        # and never request an upgrade of the distribution itself.
        args = ["/usr/bin/apt-get", "--no-remove", "install", "-y", "--no-install-recommends", *sorted(packages)]
        plan = output([args[0], "--simulate", *args[1:]], env=package_env)
        if any(line.startswith(("Remv ", "Purg ")) for line in plan.splitlines()):
            raise BuildError(localized("De bouwpakketten vereisen het verwijderen van systeempakketten. Werk Ubuntu bij via de systeemupdater en probeer opnieuw.",
                                       "The build packages require system packages to be removed. Update Ubuntu with its system updater and retry."))
        upgrades = sorted(set(re.findall(r"^Inst (\S+) \[", plan, re.M)))
    else:
        raise BuildError(localized(f"Installeer de bouwpakketten voor jouw distributie: {names}.",
                                   f"Install the build packages for your distribution: {names}."))
    if packages:
        notice(f"WinPoint vraagt toestemming om de benodigde bouwpakketten te installeren ({names}). Dit is meestal eenmalig.",
               f"WinPoint is requesting permission to install the required build packages ({names}). This is usually a one-time step.")
        if upgrades:
            changed = ", ".join(upgrades)
            notice(f"Ubuntu moet voor deze bouwpakketten ook de volgende bestaande pakketten bijwerken: {changed}.",
                   f"Ubuntu also needs to update the following installed packages for these build tools: {changed}.")
        check_cancelled()
        # Allow the privileged package manager to finish its transaction if cancellation is requested.
        result = subprocess.run([*auth, *args], env=package_env, stdin=None if terminal else subprocess.DEVNULL,
                                stderr=None if terminal else subprocess.PIPE, text=True, check=False)
        check_cancelled()
        code = result.returncode
        if not terminal:
            sys.stderr.write(result.stderr or "")
            if code == 127 and "No authentication agent found" in (result.stderr or ""):
                code = ask_in_terminal(args, names)
                if code is None:
                    raise BuildError(localized(f"Er kon niet om je wachtwoord worden gevraagd. Open een terminal, voer `sudo {' '.join(args)}` uit en probeer de update opnieuw.",
                                               f"Your password could not be requested. Open a terminal, run `sudo {' '.join(args)}` and retry the update."))
        if code:
            raise BuildError(localized("Installatie van de bouwpakketten is geannuleerd of mislukt. Controleer je internetverbinding en systeemupdates, en probeer opnieuw.",
                                       "Build package installation was cancelled or failed. Check your internet connection and system updates, then retry."))
    if missing_packages(arch):
        raise BuildError(localized("De vereiste bouwomgeving is nog niet beschikbaar (Rust 1.92+, GTK 4.22+). Werk je systeem bij en probeer opnieuw.",
                                   "The required build environment is still unavailable (Rust 1.92+, GTK 4.22+). Update your system and retry."))


def private_directory(path: Path) -> None:
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid():
        raise BuildError(f"Invalid local build cache: {path}")
    path.chmod(0o700)


def sync_path(source: Path, destination: Path) -> None:
    """Retain the source path and mtimes of unchanged files for Cargo fingerprints."""
    check_cancelled()
    if source.is_symlink() or destination.is_symlink():
        raise BuildError(f"Unexpected symbolic link in build source: {source}")
    if source.is_dir():
        if destination.exists() and not destination.is_dir():
            destination.unlink()
        destination.mkdir(parents=True, exist_ok=True)
        children = {p.name: p for p in source.iterdir() if p.name not in IGNORED and p.suffix != ".pyc"}
        for path in destination.iterdir():
            if path.name not in children:
                if path.is_dir() and not path.is_symlink():
                    shutil.rmtree(path)
                else:
                    path.unlink()
        for name, child in children.items():
            sync_path(child, destination/name)
    elif source.is_file():
        if destination.is_dir():
            shutil.rmtree(destination)
        destination.parent.mkdir(parents=True, exist_ok=True)
        if not destination.is_file() or not filecmp.cmp(source, destination, shallow=False):
            # Never keep an old archive timestamp on changed files. Cargo's mtime check
            # must notice edits even when releases have reproducible archive timestamps.
            with tempfile.NamedTemporaryFile(dir=destination.parent, delete=False) as temporary:
                path = Path(temporary.name)
            try:
                shutil.copyfile(source, path)
                path.chmod(source.stat().st_mode & 0o777)
                os.replace(path, destination)
            finally:
                path.unlink(missing_ok=True)
        else:
            mode = source.stat().st_mode & 0o777
            if destination.stat().st_mode & 0o777 != mode:
                destination.chmod(mode)
    else:
        raise BuildError(f"Missing build source: {source}")


def build_jobs() -> int:
    override = os.environ.get("WIN11_BUILD_JOBS")
    if override:
        if not override.isdecimal() or int(override) < 1:
            raise BuildError("WIN11_BUILD_JOBS must be a positive integer")
        return int(override)
    cpus = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else (os.cpu_count() or 1)
    available_kb = 0
    try:
        line = re.search(r"^MemAvailable:\s+(\d+)", Path("/proc/meminfo").read_text(), re.M)
        available_kb = int(line[1]) if line else 0
    except OSError:
        pass
    return max(1, min(cpus, 6, (available_kb - 1536 * 1024) // (3 * 1024 * 1024)))


def build_environment(cache: Path) -> tuple[dict, Path, str]:
    rust = output(["rustc", "--version", "--verbose"])
    host = re.search(r"^host: (\S+)$", rust, re.M)
    if not host:
        raise BuildError("Could not determine the native Rust target")
    libraries = [output(["pkg-config", "--modversion", item[0].split()[0]]) for item in LIBRARIES]
    signature = "\n".join([rust, output(["cargo", "--version"]), output(["cc", "--version"]),
                            *libraries, os.uname().machine, f"release.lto={LOCAL_RELEASE_LTO}"])
    target = cache/"target"/hashlib.sha256(signature.encode()).hexdigest()[:20]
    for path in (cache/"cargo", cache/"target", target):
        private_directory(path)
    env = os.environ.copy()
    for name in list(env):
        if name.startswith(("CARGO_TARGET_", "CARGO_PROFILE_", "CARGO_BUILD_")) or name in {
            "CARGO_NET_OFFLINE", "CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER", "RUSTDOCFLAGS", "WIN11_BUILD_DIR", "WIN11_NATIVE_BUILD_DIR",
        }:
            env.pop(name)
    # Keep optimized release code and stripped binaries. Full link-time optimization
    # otherwise optimizes the large shared Rust libraries again for every executable.
    env.update(CARGO_HOME=str(cache/"cargo"), CARGO_TARGET_DIR=str(target),
               CARGO_PROFILE_RELEASE_LTO=LOCAL_RELEASE_LTO,
               WIN11_BUILD_JOBS=str(build_jobs()), WIN11_LANG=LANG)
    return env, target, host[1]


def publish_binaries(target: Path, destination: Path, identity: dict) -> None:
    """Publish the complete local generation in one rename; keep the old one until then."""
    stage = Path(tempfile.mkdtemp(prefix=".winpoint-build-", dir=destination.parent))
    backup = stage.with_name(stage.name + "-previous")
    try:
        paths = [target/"release"/name for name in install.BINS]
        if any(path.is_symlink() or not install.executable(path) for path in paths):
            raise BuildError("Cargo did not produce all WinPoint programs")
        if build_arch.payload_arch(paths) != os.uname().machine:
            raise BuildError("The compiled programs do not match this computer's architecture")
        marker = f"WinPoint {identity['version']}\n".encode()
        if marker not in (target/"release/winp-panel").read_bytes():
            raise BuildError("Cargo produced a different WinPoint version")
        hashes = {}
        for source in paths:
            check_cancelled()
            path = stage/source.name
            shutil.copyfile(source, path)
            path.chmod(0o755)
            with path.open("rb") as stream:
                hashes[path.name] = hashlib.file_digest(stream, "sha256").hexdigest()
        # A previous source updater reads this exact path after a local build. Its
        # compatibility link stays inside the temporary bundle, outside install.BINS.
        os.link(stage/"winp-panel", stage/"win11-panel")
        (stage/install.LOCAL_BUILD_MARKER).write_text(json.dumps({"source": identity, "arch": os.uname().machine,
                                                                 "sha256": hashes}) + "\n")
        check_cancelled()
        if os.path.lexists(destination):
            allowed = set(install.BINS) | {install.LOCAL_BUILD_MARKER, "win11-panel"}
            alias = destination/"win11-panel"
            program = destination/"winp-panel"
            if (destination.is_symlink() or not destination.is_dir()
                    or set(path.name for path in destination.iterdir()) - allowed
                    or any(path.is_symlink() or not path.is_file() for path in destination.iterdir())
                    or (alias.exists() and (not program.exists() or not alias.samefile(program)))):
                raise BuildError(f"Cannot replace unknown files in {destination}")
            os.replace(destination, backup)
        try:
            os.replace(stage, destination)
        except OSError:
            if backup.exists():
                os.replace(backup, destination)
            raise
        if backup.exists():
            shutil.rmtree(backup)
    finally:
        if stage.exists():
            shutil.rmtree(stage)


def reuse_legacy_cache(cache: Path) -> None:
    """Move only an idle, owned compiler cache. Older updater jobs keep their own paths."""
    old = cache.parent.parent/install.OLD_ROOT/"source-build"
    if (os.path.lexists(cache) or not install.own_entry(old.parent, stat.S_ISDIR)
            or not install.own_entry(old, stat.S_ISDIR)
            or not install.own_entry(old/"build.lock", stat.S_ISREG)):
        return
    with os.fdopen(os.open(old/"build.lock", os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC), "r") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise BuildError(localized("WinPoint wordt al gebouwd. Wacht tot de andere installatie klaar is.",
                                       "WinPoint is already building. Wait for the other installation to finish.")) from None
        if not os.path.lexists(cache) and os.path.samefile(lock.fileno(), old/"build.lock"):
            old.rename(cache)


def build(root: Path, destination: Path, allow_install: bool) -> None:
    if os.geteuid() == 0:
        raise BuildError(localized("Open de WinPoint-installer als gewone gebruiker.", "Open the WinPoint installer as a regular user."))
    if destination.parent != root or destination.name != "bin":
        raise BuildError("The output must be the bin directory of the source tree")
    if os.uname().machine not in ("x86_64", "aarch64"):
        raise BuildError(localized("WinPoint ondersteunt x86-64 en ARM64.", "WinPoint supports x86-64 and ARM64."))
    identity = install.source_identity(root)
    for name in ("Cargo.lock", "native/Cargo.toml", "native/Cargo.lock", "scripts/build.sh"):
        if not (root/name).is_file() or (root/name).is_symlink():
            raise BuildError(f"Missing source release input: {name}")
    cache = install.cache_home()/"winp-gnome/source-build"
    private_directory(cache.parent)
    reuse_legacy_cache(cache)
    private_directory(cache)
    lock_path = cache/"build.lock"
    fd = os.open(lock_path, os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    with os.fdopen(fd, "w") as lock:
        info = os.fstat(lock.fileno())
        if info.st_uid != os.getuid() or not stat.S_ISREG(info.st_mode):
            raise BuildError(f"Invalid build lock: {lock_path}")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise BuildError(localized("WinPoint wordt al gebouwd. Wacht tot de andere installatie klaar is.",
                                       "WinPoint is already building. Wait for the other installation to finish.")) from None
        check_cancelled()
        find_user_rust()
        ensure_dependencies(allow_install)
        env, target, rust_target = build_environment(cache)
        workspace = cache/"source"
        private_directory(workspace)
        for name in SOURCE_FILES:
            sync_path(root/name, workspace/name)
        notice("WinPoint bereidt de Rust-crates voor. Eerder gedownloade afhankelijkheden worden hergebruikt.",
               "WinPoint is preparing the Rust crates. Previously downloaded dependencies are reused.")
        for manifest in ("Cargo.toml", "native/Cargo.toml"):
            fetch = ["cargo", "fetch", "--locked", "--manifest-path", manifest, "--target", rust_target]
            if command([*fetch, "--offline"], cwd=workspace, env=env, quiet=True):
                if command(fetch, cwd=workspace, env=env):
                    raise BuildError(localized("De Rust-crates konden niet worden gedownload. Controleer je internetverbinding en probeer opnieuw.",
                                               "Rust crates could not be downloaded. Check your internet connection and retry."))
        # Lower priority keeps the existing desktop responsive while Cargo is working.
        os.nice(10)
        jobs = int(env["WIN11_BUILD_JOBS"])
        tasks_nl = "bouwtaak" if jobs == 1 else "bouwtaken"
        tasks_en = "build job" if jobs == 1 else "build jobs"
        notice(f"WinPoint {identity['version']} wordt lokaal gebouwd ({jobs} {tasks_nl}). De eerste keer kan dit lang duren.",
               f"WinPoint {identity['version']} is building locally ({jobs} {tasks_en}). The first build can take a long time.")
        if command(["/bin/bash", str(workspace/"scripts/build.sh")], cwd=workspace, env=env):
            raise BuildError(localized("De lokale build is mislukt. Bekijk de bouwdetails en probeer na een systeem- of WinPoint-update opnieuw.",
                                       "The local build failed. Review the build details and retry after a system or WinPoint update."))
        check_cancelled()
        publish_binaries(target, destination, identity)
        notice("De lokale WinPoint-build is voltooid.", "The local WinPoint build is complete.")


def main() -> int:
    global LANG
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--install-dependencies", action="store_true")
    parser.add_argument("--lang", choices=("nl", "en"), default=os.environ.get("WIN11_LANG", install.guess_language(os.environ)[0]).lower())
    args = parser.parse_args()
    LANG = args.lang
    install.set_language(LANG)
    signal.signal(signal.SIGTERM, cancel_signal)
    signal.signal(signal.SIGINT, cancel_signal)
    try:
        build(args.source_root.resolve(), args.output.absolute(), args.install_dependencies)
    except Cancelled:
        notice("De lokale build is geannuleerd. Je huidige WinPoint-installatie blijft beschikbaar.",
               "The local build was cancelled. Your current WinPoint installation remains available.")
        return 130
    except (BuildError, OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        install.acrylic_message(str(error), warning=True)
        notice("Controleer de bouwdetails, vrije schijfruimte en beschikbare systeempakketten en probeer opnieuw.",
               "Check the build details, free disk space and available system packages, then retry.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
