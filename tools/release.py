#!/usr/bin/env python3
"""Prepare WinPoint releases from a single Git commit. Publication stays manual.

    python3 -B tools/release.py bump X.Y.Z
    python3 -B tools/release.py check [X.Y.Z]
    python3 -B tools/release.py package [--source REV] [--output-dir DIR]
    python3 -B tools/release.py build X.Y.Z [--source REV] [--offline]

package exports the selected commit (default HEAD) without a compiler or GitHub.
build checks that the tag is new, packages the selected commit (default main),
and prints the draft and publication commands. Neither action runs these commands.
Only build contacts origin, for git ls-remote unless --offline was given.

Both commands produce a source archive, a graphical setup script containing
source, and a SHA-256 file for each. The same four assets serve both processors.
See docs/RELEASING.md for the release checks and the winpoint.nl update.
"""

from __future__ import annotations

import argparse
import filecmp
import gzip
import hashlib
import importlib.util
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path, PurePosixPath

G = Path(__file__).resolve().parent.parent
REPO = "roboburr/WinPoint"
PUBLISHED = "main"
GRAPHICAL = "WinPoint-Installer.sh"
SETUP_SOURCE = tuple("tools/appimage-installer/" + name for name in (
    "README.md", "backend.py", "bootstrap.py", "python-setup.h", "setup.c",
    "package-source.py", "source-launcher.sh",
))
QUICK_SOURCE = ("tools/quickinstall/README.md", "tools/quickinstall/install.sh",
                "tools/quickinstall/website-command.txt")
# Export only tracked project inputs. Keep the historical AppImage runtime, CI
# outputs, build caches and local configuration out of the distribution.
SOURCE_PATHS = (
    "host", "native", "scripts", "extension", "vendor", "Cargo.toml", "Cargo.lock",
    "CHANGELOG.md", "README.md", "README.nl.md", "docs", "logo-circle.png", "LICENSE",
    "THIRD_PARTY_NOTICES.md", "LICENSES", "tools/h-remnants.sh", "tools/release.py",
    "VALIDATION_SETTINGS.md", *SETUP_SOURCE, *QUICK_SOURCE,
)
# Compare the system files written by this release with those of the previous release.
SYSTEM_PATHS = ("scripts", "host/data")
# Ubuntu 26.04’s /usr/share/gnome-shell/modes/ubuntu.json: the second fake system root has it (winpoint.json copies
# its stylesheetName, themeResourceName and iconsResourceName), the first has none, as on a GNOME without Ubuntu's mode
UBUNTU_MODE = {
    "parentMode": "user",
    "stylesheetName": "Yaru/gnome-shell.css",
    "colorScheme": "prefer-light",
    "themeResourceName": "theme/Yaru/gnome-shell-theme.gresource",
    "iconsResourceName": "theme/Yaru/gnome-shell-icons.gresource",
    "debugFlags": ["backtrace-crashes-all"],
    "enabledExtensions": ["ubuntu-dock@ubuntu.com", "ubuntu-appindicators@ubuntu.com", "ding@rastersoft.com",
                          "tiling-assistant@ubuntu.com", "snapd-prompting@canonical.com",
                          "snapd-search-provider@canonical.com", "web-search-provider@ubuntu.com"],
}
# install.py --check reports the following systemFiles names.
CHANGED = {"session": "the login-session files of scripts/install-session.py",
           "system": "the system files of host/data (scripts/install-system.py)"}
VERSION_RE = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
# the places of the version (bump rewrites the second group of each, exactly once, and the group "again" where a
# place names the version twice: the README's install line, install_line())
README_LINE = re.compile(r'(cd "\$\(xdg-user-dir DOWNLOAD\)" && tar -xzf winpoint-)([^-\s]*)(-source\.tar\.gz && '
                         r'\./winpoint-)(?P<again>[^/\s]*)(/scripts/install\.sh)')
ACRYLIC_SOURCE = "host/data/hyprland/acrylic-plugin/main.cpp"
ACRYLIC_VERSION = re.compile(r'(^[ \t]*return\s*\{\s*"winpoint-acrylic"\s*,\s*"[^"\n]*"\s*,\s*"WinPoint"\s*,\s*")'
                             r'([^"\n]*)("\s*\}\s*;)', re.M)
PLACES = (
    ("Cargo.toml", re.compile(r'(\[workspace\.package\]\n(?:[^\[\n][^\n]*\n|\n)*?version = ")([^"]*)(")')),
    ("Cargo.lock", re.compile(r'(\[\[package\]\]\nname = "winp-host"\nversion = ")([^"]*)(")')),
    ("extension/metadata.json", re.compile(r'("version-name": ")([^"]*)(")')),
    (ACRYLIC_SOURCE, ACRYLIC_VERSION),
    ("README.md", README_LINE),
    ("README.nl.md", README_LINE),
)


def fail(message: str) -> None:
    raise SystemExit(f"release: {message}")


def version_arg(text: str) -> str:
    if not VERSION_RE.fullmatch(text):
        raise argparse.ArgumentTypeError(f"{text!r} is not X.Y.Z (no prerelease part, no leading zeros)")
    return text


def git(*args: str, check: bool = True, **kw) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "-C", str(G), *args], check=check, text=kw.pop("text", True),
                          capture_output=kw.pop("capture_output", True), **kw)


def install_line(name: str, top: str) -> str:
    """The line to paste for the tarball `name` with its top folder `top` (README's and the release notes')."""
    return f'cd "$(xdg-user-dir DOWNLOAD)" && tar -xzf {name} && ./{top}/scripts/install.sh'


def versions() -> dict[str, str | None]:
    """Each place's version (None when a place has none; both of a line that names it twice, when they differ)."""
    out = {}
    for name, pattern in PLACES:
        match = pattern.search((G / name).read_text(encoding="utf-8"))
        if match and "again" in pattern.groupindex and match.group("again") != match.group(2):
            out[name] = f"{match.group(2)} and {match.group('again')}"
        else:
            out[name] = match.group(2) if match else None
    return out


def bumped(match: re.Match, version: str) -> str:
    """`match`'s text with its version (group 2, and the group "again" when the place has it) set to `version`."""
    spans = [match.span(2)] + ([match.span("again")] if "again" in match.re.groupindex else [])
    text, at = "", match.start()
    for start, end in spans:
        text += match.string[at:start] + version
        at = end
    return text + match.string[at:match.end()]


def changelog_section(version: str, text: str | None = None) -> str | None:
    """The text of CHANGELOG.md's ``## version`` section (up to the next ``## ``), or None; `text` is another
    CHANGELOG.md (a commit's) instead of the working tree's."""
    if text is None:
        try:
            text = (G / "CHANGELOG.md").read_text(encoding="utf-8")
        except OSError:
            return None
    match = re.search(rf"^## {re.escape(version)}[ \t]*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    return match.group(1).strip() + "\n" if match else None


# ------------------------------------------------------------------------------------------ bump and check

def write_atomic(path: Path, text: str) -> None:
    """`text` into `path` through a temporary file in the same folder (its mode kept) and a rename."""
    mode = path.stat().st_mode & 0o7777
    fd, temp = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as out:
            out.write(text)
        os.chmod(temp, mode)
        os.replace(temp, path)
    except BaseException:
        Path(temp).unlink(missing_ok=True)
        raise


def cmd_bump(args) -> int:
    old = versions()
    # every place first: a tree is bumped whole or not at all
    changed, problems = [], []
    for name, pattern in PLACES:
        path = G / name
        text = path.read_text(encoding="utf-8")
        new, count = pattern.subn(lambda m: bumped(m, args.version), text)
        if count != 1:
            problems.append(f"{name}: expected one version, found {count}")
        elif new != text:
            changed.append((path, new))
    if problems:
        fail("; ".join(problems) + " (nothing was changed)")
    for path, new in changed:
        write_atomic(path, new)
    print(f"version {', '.join(sorted({v or '?' for v in old.values()}))} -> {args.version} in "
          f"{', '.join(name for name, _ in PLACES)}")
    if not changelog_section(args.version):
        print(f"next: add a '## {args.version}' section to CHANGELOG.md, then commit the release inputs")
    return 0


def problems_of_check(version: str | None) -> list[str]:
    found = versions()
    problems = [f"{name} has no version" for name, value in found.items() if value is None]
    values = {value for value in found.values() if value}
    if len(values) > 1:
        problems.append("the versions differ: " + ", ".join(f"{name} {value}" for name, value in found.items()))
    elif version and values != {version}:
        problems.append(f"the version is {', '.join(values) or 'missing'}, not {version}")
    wanted = version or next(iter(values), None)
    if wanted and not changelog_section(wanted):
        problems.append(f"CHANGELOG.md has no '## {wanted}' section")
    return problems


def cmd_check(args) -> int:
    problems = problems_of_check(args.version)
    found = versions()
    print(f"version: {found['Cargo.toml']} (Cargo.toml, Cargo.lock {found['Cargo.lock']}, metadata.json "
          f"{found['extension/metadata.json']}, winpoint-acrylic {found[ACRYLIC_SOURCE]}, "
          f"README.md {found['README.md']}, README.nl.md {found['README.nl.md']})")
    for problem in problems:
        print(f"FAIL {problem}")
    print("check: " + ("OK" if not problems else f"{len(problems)} problem(s)"))
    return 0 if not problems else 1


# ------------------------------------------------------------------------------------------ build

def install_bins() -> tuple[tuple[str, ...], tuple[str, ...]]:
    """scripts/install.py's BINS (the 19 programs of a payload) and NATIVE_BINS (those built in native/)."""
    sys.path.insert(0, str(G / "scripts"))
    import install
    return tuple(install.BINS), tuple(install.NATIVE_BINS)


def manifests(native: bool) -> list[Path]:
    """The Cargo files of a workspace (the root's for the host, native/'s): cargo rebuilds when one changes, but its
    dep-info files do not list them."""
    if not native:
        return [G / "Cargo.toml", G / "Cargo.lock", G / "host" / "Cargo.toml"]
    return [G / rel for rel in filter(None, git("ls-files", "-z", "native").stdout.split("\0"))
            if rel.endswith(("/Cargo.toml", "/Cargo.lock"))]


def built_from(target: Path, name: str) -> list[Path]:
    """The source files cargo built ``target/name`` from: its dep-info file ``target/name.d`` (``out: dep dep …`` on
    the first line, a space in a path written ``\\ ``; a relative path is relative to the checkout)."""
    try:
        line = (target / f"{name}.d").read_text(encoding="utf-8").split("\n", 1)[0]
    except OSError:
        fail(f"{target} has no {name}.d, cargo's list of the files it built {name} from: build it again with cargo")
    deps = (part.replace("\\ ", " ") for part in re.split(r"(?<!\\) ", line.partition(": ")[2].strip()))
    return [path if path.is_absolute() else G / path for path in map(Path, filter(None, deps))]


def check_source(rev: str) -> str:
    commit = git("rev-parse", "--verify", "--end-of-options", f"{rev}^{{commit}}", check=False)
    if commit.returncode:
        fail(f"--source {rev} is not a commit")
    diff = git("diff", "--name-only", commit.stdout.strip(), "--", *SOURCE_PATHS, check=False)
    if diff.returncode or diff.stdout.strip():
        names = diff.stdout.split()
        fail(f"the working tree differs from {rev} in {len(names)} file(s) ({', '.join(names[:5])}): commit and "
             f"publish first (the tag goes on {PUBLISHED}), or pass --source")
    return commit.stdout.strip()


def check_tag(version: str, offline: bool) -> None:
    tag = f"v{version}"
    if git("rev-parse", "-q", "--verify", f"refs/tags/{tag}", check=False).returncode == 0:
        fail(f"the tag {tag} exists here already")
    if offline:
        print(f"note: --offline: run 'git ls-remote --tags origin {tag}' before pushing (it must print nothing)")
        return
    remote = git("ls-remote", "--tags", "origin", f"refs/tags/{tag}", check=False, timeout=60)
    if remote.returncode:
        fail(f"git ls-remote origin failed: {remote.stderr.strip()[:200]} (pass --offline to skip it)")
    if remote.stdout.strip():
        fail(f"the tag {tag} exists on origin already")


def check_build(build: Path, version: str, host_target: Path, native_target: Path) -> str:
    bins, native = install_bins()
    missing = [name for name in bins if not (build / name).is_file() or not os.access(build / name, os.X_OK)]
    if missing:
        fail(f"{build} lacks {len(missing)} of the {len(bins)} programs: {', '.join(missing)}")
    # the times are those of cargo's own files (a copy made with plain cp has the time of the copy), against the files
    # cargo built each one from (its dep-info: a test-only file is no reason to rebuild) and its workspace's manifests
    root = G.resolve()
    targets = {False: (host_target, "--host-target"), True: (native_target, "--native-target")}
    for is_native in (False, True):
        target, option = targets[is_native]
        names = [name for name in bins if (name in native) == is_native]
        absent = [name for name in names if not (target / name).is_file()]
        if absent:
            fail(f"{target} has no {', '.join(absent[:4])}{' …' if len(absent) > 4 else ''}: pass the folder cargo "
                 f"built them in as {option}")
        other = [name for name in names if not filecmp.cmp(build / name, target / name, shallow=False)]
        if other:
            fail(f"{', '.join(other[:4])}{' …' if len(other) > 4 else ''} in {build} are not the ones in {target}: "
                 f"copy the programs again (or pass the folder they were built in as {option})")
        cargo_files = manifests(is_native)
        stale = []
        for name in names:
            built = (target / name).stat().st_mtime
            sources = [path for path in built_from(target, name) if path.resolve().is_relative_to(root)]
            if not sources:
                fail(f"{target / name} was not built from {G} (its {name}.d names no file here): build it here")
            newer = [path for path in sources + cargo_files if not path.exists() or path.stat().st_mtime > built]
            if newer:
                # name the newest (a gone file first)
                stale.append((name, max(newer, key=lambda path: path.stat().st_mtime if path.exists() else 1e18)))
        if stale:
            listed = ", ".join(name for name, _ in stale[:4]) + (" …" if len(stale) > 4 else "")
            changed = stale[0][1].resolve()
            changed = changed.relative_to(root) if changed.is_relative_to(root) else changed
            fail(f"{listed} in {target} are older than {changed} (or it is gone): build again and copy the programs")
    if f"WinPoint {version}\n".encode() not in (build / "winp-panel").read_bytes():
        fail(f"{build / 'winp-panel'} has no 'WinPoint {version}' marker: it was built for another version")
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
    from build_arch import payload_arch
    return payload_arch(build / name for name in bins)


def unpack_source(rev: str, into: Path, *paths: str) -> None:
    """`rev`'s tree (only `paths` when given) unpacked into the new folder `into`."""
    into.mkdir()
    # Read a local Git commit. Preserve ./ in icon symlinks byte for byte for
    # vendor/icon-bundle.json, and avoid keeping the entire vendor tree in RAM.
    with tempfile.TemporaryFile() as out:
        subprocess.run(["git", "-C", str(G), "archive", "--format=tar", rev, *paths],
                       check=True, stdout=out, stderr=subprocess.PIPE)
        out.seek(0)
        with tarfile.open(fileobj=out) as tar:
            tar.extractall(into, filter="tar")


def tarball_problems(path: Path, top: str) -> list[str]:
    """The update check's rules for a release tarball (design §3.2 step 6)."""
    problems = []
    with tarfile.open(path, "r:gz") as tar:
        for member in tar:
            name = PurePosixPath(member.name)
            if name.is_absolute() or ".." in name.parts or name.parts[:1] != (top,):
                problems.append(f"{member.name}: outside {top}/")
            elif member.islnk() or member.isdev() or member.isfifo():
                problems.append(f"{member.name}: a hard link, device or fifo")
            elif member.issym():
                # resolved from the link's folder; a ".." above the extraction folder is an escape, never clamped
                # (``a/b -> ../../../winpoint-V/c`` climbs out and back into a folder that is only named like ours)
                target = PurePosixPath(member.linkname)
                parts, escaped = [*name.parent.parts], False
                for part in target.parts:
                    if part == "..":
                        if not parts:
                            escaped = True
                            break
                        parts.pop()
                    elif part != ".":
                        parts.append(part)
                if escaped or target.is_absolute() or parts[:1] != [top]:
                    problems.append(f"{member.name}: a symbolic link out of {top}/ ({member.linkname})")
            elif not (member.isfile() or member.isdir()):
                problems.append(f"{member.name}: an unknown member type")
    return problems


def publish_commands(version: str, source: str, notes: str, assets: list[str], digests: list[str]) -> list[str]:
    """The publishing lines `build` prints (none of them runs here): the annotated tag on `source`, its push, a draft
    release with the four assets, the draft's asset list with the digest GitHub computed for each (the updater's trust
    anchor, which must be `digests`, in the order of `assets`), a fast-forward of stable to the tested commit, and
    only then publishing it: with immutable releases
    the assets of a published release cannot be replaced any more, a draft's can."""
    if [Path(path).name for path in assets] != asset_names(version) or len(digests) != len(assets):
        fail("publication requires the source archive, setup script and their two checksum files")
    shown = ", ".join(f"{Path(asset).name} sha256:{digest}" for asset, digest in zip(assets, digests))
    return [
        f'git tag -a v{version} {source} -m "WinPoint {version}"',
        f"git push origin v{version}",
        f'gh release create v{version} --repo {REPO} --draft --verify-tag --title "WinPoint {version} (Stable)" \\',
        f"   --notes-file {notes} \\",
        "   " + " ".join(assets),
        f"gh release view v{version} --repo {REPO} --json assets   # {len(assets)} assets; confirm each shows its "
        f"digest: {shown}; publish only when every one matches, else fix the draft first (gh release upload "
        "--clobber, gh release delete-asset)",
        f"git push origin {source}:refs/heads/stable && gh release edit v{version} --repo {REPO} --draft=false --latest",
    ]


def previous_tag(version: str) -> str | None:
    tags = [t for t in git("tag", "-l", "v*").stdout.split() if VERSION_RE.fullmatch(t[1:])]
    older = [t for t in tags if tuple(map(int, t[1:].split("."))) < tuple(map(int, version.split(".")))]
    return max(older, key=lambda t: tuple(map(int, t[1:].split("."))), default=None)


def load_script(path: Path, name: str):
    """A script of an unpacked revision as a module of its own, the way install.py loads install-session.py (not in
    sys.modules, so two revisions never mix); None when the revision has no such file."""
    if not path.is_file():
        return None
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def written(tree: Path, roots: list[Path]):
    """What the revision unpacked in `tree` puts on the system: its install-session.py (the module, None without
    one), per fake system root in `roots` the session files of it ({destination: bytes}, None without the script),
    and its install-system.py's files in host/data ({name: bytes, None when missing})."""
    session = load_script(tree/"scripts/install-session.py", "release_install_session")
    sessions = None
    if session is not None:
        sessions = []
        for root in roots:
            files = session.contents(root)
            sessions.append({f"{entry[1]}/{entry[0]}": files[entry[0]] for entry in session.FILES})
    system = load_script(tree/"scripts/install-system.py", "release_install_system")
    data = {}
    for entry in system.FILES if system is not None else ():
        try:
            data[entry[0]] = (tree/"host/data"/entry[0]).read_bytes()
        except OSError:
            data[entry[0]] = None
    return session, sessions, data


def session_changed(prev_files: list[dict[str, bytes]] | None, new, new_files: list[dict[str, bytes]] | None,
                    roots: list[Path]) -> bool:
    """"session" as the new revision's install.py --check finds it (system_files): on each root, with the previous
    revision's four files installed there, the new install-session.py's installed() and stale(). A script without
    stale() (0.9.0's) compares the bytes, as its --check did; nothing installed before is no change."""
    if prev_files is None:
        return False
    if new is None or not (hasattr(new, "stale") and hasattr(new, "installed")):
        return prev_files != new_files
    for root, files in zip(roots, prev_files):
        for destination, data in files.items():
            path = root/destination.lstrip("/")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        if new.installed(root) and new.stale(root):
            return True
    return False


def system_changes(prev: str, commit: str) -> list[str]:
    """What `commit`'s install.py --check would find changed on a PC set up with `prev`, in its names:
    "session" (`prev`'s contents() on the two fake roots, judged by `commit`'s install-session.py: session_changed)
    and "system" (the files of install-system.py in host/data, byte for byte); the updater blocks a release with
    either ("manual"). What `prev` did not install (no install-session.py, a file its install-system.py does not
    list) is no change."""
    with tempfile.TemporaryDirectory(prefix="winpoint-system-") as temp:
        temp = Path(temp)
        plain, ubuntu = temp/"root", temp/"root-ubuntu"
        plain.mkdir()
        mode = ubuntu/"usr/share/gnome-shell/modes/ubuntu.json"
        mode.parent.mkdir(parents=True)
        mode.write_text(json.dumps(UBUNTU_MODE, indent=4) + "\n", encoding="utf-8")
        found = {}
        for label, rev in (("prev", prev), ("new", commit)):
            try:
                unpack_source(rev, temp/label, *SYSTEM_PATHS)
                found[label] = written(temp/label, [plain, ubuntu])
            except subprocess.CalledProcessError as error:
                detail = error.stderr.decode(errors="replace").strip()[:200]
                fail(f"git archive {rev} {' '.join(SYSTEM_PATHS)} failed: {detail}")
            except Exception as error:   # a script of that revision that does not load or has no contents()
                fail(f"{rev}'s install-session.py or install-system.py: {type(error).__name__}: {error}")
        (_prev, prev_session, prev_system), (new, new_session, new_system) = found["prev"], found["new"]
        changed = []
        try:
            if session_changed(prev_session, new, new_session, [plain, ubuntu]):
                changed.append("session")
        except Exception as error:   # the new script's installed() or stale() fails on a root
            fail(f"{commit}'s install-session.py: {type(error).__name__}: {error}")
        if any(name in prev_system and prev_system[name] != data for name, data in new_system.items()):
            changed.append("system")
        return changed


def asset_names(version: str) -> list[str]:
    """The complete list, in the order used in the draft and digest review."""
    archive = f"winpoint-{version}-source.tar.gz"
    return [archive, archive + ".sha256", GRAPHICAL, GRAPHICAL + ".sha256"]


def release_notes(section: str, name: str, top: str, changes: list[str]) -> str:
    update = ("WinPoint’s system files changed. Run the installer for this release to update them."
              if changes else "For later source releases, check **Settings › Update & recovery**.")
    return (f"{section}\n"
            f"**Install from source**\n\n"
            f"Ubuntu and Omarchy use the same files on x86-64 and ARM64. Download `{GRAPHICAL}`. In WinPoint 1.0.0 "
            f"or later, open it in File Explorer and choose **Run**. For a first installation, open a terminal in its folder "
            f"and run `sh ./{GRAPHICAL}` as your normal user. The wizard and WinPoint compile on your computer. "
            "Allow internet access for build tools and dependencies. The initial build can take time and several GiB of disk space.\n\n"
            "**Upgrading from 0.9.50 or earlier?** Download the [WinPoint Setup shortcut](https://winpoint.nl/WinPoint-Installer.desktop) "
            "and open it in File Explorer. Choose **Allow launching**. Close all other WinPoint apps, then choose "
            "**Pause WinPoint and install** if the wizard offers it. Setup pauses the taskbar and restores it if cancelled or "
            "if installation fails before migration completes. If WinPoint cannot safely be paused, sign in to the regular Ubuntu "
            "session or stop WinPoint on Omarchy with `~/.local/bin/winpoint-hyprland --off` and retry. "
            "Run the source installer once to move your settings and calendar, then sign out and back in. "
            "Older updaters look for precompiled downloads.\n\n"
            f"**Already using 0.9.51 or newer?** {update}\n\n"
            f"**Manual installation**\n\nDownload `{name}` into your Downloads folder. "
            "Use the named release asset. GitHub’s automatic source archives lack the release metadata.\n\n"
            "To verify the archive first, download its matching checksum and check for OK.\n\n"
            "```bash\n"
            f'cd "$(xdg-user-dir DOWNLOAD)" && sha256sum -c {name}.sha256\n'
            "```\n\n"
            "Install the downloaded version with this command.\n\n"
            "```bash\n"
            f"{install_line(name, top)}\n"
            "```\n\n"
            "Approve system changes when prompted. On Ubuntu, sign out and choose **WinPoint** at login. "
            "On Omarchy, open **WinPoint startup** and enable it, then sign out and back in.\n")


def validate_tree(root: Path, version: str) -> None:
    """Check release inputs in the exported tree, before creating either asset."""
    required = (
        "Cargo.toml", "Cargo.lock", "host/Cargo.toml", "native/Cargo.toml", "native/Cargo.lock",
        "extension/metadata.json", "extension/extension.js", "scripts/build-source.py",
        "scripts/build_arch.py", "scripts/install.py", "scripts/install-session.py", "scripts/install-system.py",
        "scripts/upgrade_pause.py",
        "scripts/uninstall.py", "scripts/rebuild-acrylic.py", "scripts/icon_bundle.py",
        "scripts/verify-ui.py", "scripts/file_portal.py", "vendor/ICON_PROVENANCE.md",
        "vendor/ui-sha256.json", "vendor/icon-bundle.json", "host/data/hyprland/acrylic-plugin/CMakeLists.txt",
        ACRYLIC_SOURCE, "LICENSE", "THIRD_PARTY_NOTICES.md", "LICENSES/RUST-CRATES.md",
        "LICENSES/MIT.txt", "LICENSES/GPL-3.0.txt", "LICENSES/CC0-1.0.txt", "LICENSES/PSF-2.0.txt",
        "LICENSES/Unicode-3.0.txt", "LICENSES/Apache-2.0.txt", "LICENSES/Zlib.txt",
        "logo-circle.png", *SETUP_SOURCE, *QUICK_SOURCE,
    )
    for name in required:
        path = root/name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            fail(f"missing release input {name}")
    cargo = tomllib.loads((root/"Cargo.toml").read_text(encoding="utf-8"))
    extension = json.loads((root/"extension/metadata.json").read_text(encoding="utf-8"))
    if cargo["workspace"]["package"]["version"] != version or extension["version-name"] != version:
        fail("exported workspace and GNOME versions must match the release")
    for name in ("scripts/install.sh", "scripts/build.sh", "scripts/uninstall.sh", "tools/quickinstall/install.sh"):
        path = root/name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size or not os.access(path, os.X_OK):
            fail(f"missing executable {name}")
    system = load_script(root/"scripts/install-system.py", "release_system")
    for name, _, mode in system.FILES:
        path = root/"host/data"/name
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            fail(f"missing system integration file {name}")
        path.chmod(mode)
    subprocess.run([sys.executable, "-I", "-B", root/"scripts/verify-ui.py"], check=True)
    icons = load_script(root/"scripts/icon_bundle.py", "release_icons")
    icons.validate(root/"vendor")


def validate_member(path: PurePosixPath, header: bytes = b"") -> None:
    """Rust source in host/src/bin is required. Top-level bin is build output."""
    if (path.parts[:1] == ("bin",) or {"prebuilt", "target", "__pycache__", ".git"} & set(path.parts)
            or path.suffix.lower() in {".appimage", ".pyc", ".o", ".a", ".rlib", ".dll", ".exe", ".compiled"}
            or re.search(r"\.so(?:\.\d+)*$", path.name) or header.startswith((b"\x7fELF", b"!<arch>\n"))):
        fail(f"compiled output or cache is not allowed in a source release: {path}")


def write_archive(tree: Path, archive: Path, version: str, commit: str, epoch: int) -> None:
    """Use canonical timestamps and ownership so local paths and user IDs never enter the archive."""
    marker = tree/"SOURCE.json"
    with marker.open("x", encoding="utf-8") as file:
        json.dump({"version": version, "commit": commit}, file, sort_keys=True)
        file.write("\n")

    def canonical(member: tarfile.TarInfo) -> tarfile.TarInfo:
        rel = PurePosixPath(member.name).relative_to(tree.name)
        header = b""
        if member.isfile():
            with (tree/rel).open("rb") as f:
                header = f.read(8)
        validate_member(rel, header)
        member.uid = member.gid = 0
        member.uname = member.gname = ""
        member.mtime = epoch
        member.mode = 0o777 if member.issym() else 0o755 if member.isdir() or member.mode & 0o111 else 0o644
        return member

    with archive.open("xb") as out, gzip.GzipFile(filename="", fileobj=out, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as tar:
            tar.add(tree, arcname=tree.name, filter=canonical)
    problems = tarball_problems(archive, tree.name)
    if problems:
        fail(f"{archive.name}: {'; '.join(problems[:5])}")


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def package_commit(version: str, commit: str, output: Path) -> list[Path]:
    """Generate from one exported commit, isolated from local files and CI binaries."""
    if not VERSION_RE.fullmatch(version) or not re.fullmatch(r"[a-f0-9]{40}", commit):
        fail("expected a release version and full Git commit")
    if os.environ.get("WINPOINT_HYPR_PLUGIN_DIR"):
        fail("WINPOINT_HYPR_PLUGIN_DIR is obsolete. The Acrylic plugin is built on the user's computer.")
    output.mkdir(parents=True, exist_ok=True)
    assets = [output/name for name in asset_names(version)]
    epoch = int(git("show", "-s", "--format=%ct", commit).stdout)
    with tempfile.TemporaryDirectory(prefix=".release-", dir=output) as temp:
        stage = Path(temp)
        tree = stage/f"winpoint-{version}"
        unpack_source(commit, tree, *SOURCE_PATHS)
        validate_tree(tree, version)
        archive, sha, setup, setup_sha = (stage/path.name for path in assets)
        write_archive(tree, archive, version, commit, epoch)
        sha.write_text(f"{digest(archive)}  {archive.name}\n", encoding="ascii")
        subprocess.run([sys.executable, "-I", "-B", tree/"tools/appimage-installer/package-source.py",
                        "--output", setup], check=True, cwd=tree)
        if (setup.is_symlink() or not setup.is_file() or not os.access(setup, os.X_OK)
                or not setup.read_bytes().startswith(b"#!/bin/sh\n")):
            fail(f"{setup.name} must be an executable shell script")
        for file, checksum in ((archive, sha), (setup, setup_sha)):
            if checksum.is_symlink() or checksum.read_bytes() != f"{digest(file)}  {file.name}\n".encode("ascii"):
                fail(f"wrong checksum or name in {checksum.name}")
        for path in assets:
            os.replace(stage/path.name, path)
            print(f"{path.name}  {path.stat().st_size} bytes  sha256:{digest(path)}")
    return assets


def cmd_package(args) -> int:
    problems = problems_of_check(None)
    if problems:
        fail("; ".join(problems))
    version = versions()["Cargo.toml"]
    if version is None or not VERSION_RE.fullmatch(version):
        fail("the workspace version must be X.Y.Z")
    commit = check_source(args.source)
    package_commit(version, commit, args.output_dir.resolve())
    print(f"Packaged WinPoint {version} from {commit}")
    return 0


def cmd_build(args) -> int:
    version = args.version
    problems = problems_of_check(version)
    if problems:
        fail("; ".join(problems))
    check_tag(version, args.offline)
    commit = check_source(args.source)
    section = changelog_section(version, git("show", f"{commit}:CHANGELOG.md").stdout)
    if not section:
        fail(f"{args.source} has no '## {version}' section in CHANGELOG.md")
    dist = G/"dist"
    assets = package_commit(version, commit, dist)
    prev = previous_tag(version)
    changes = system_changes(prev, commit) if prev else []
    if changes:
        print(f"Changes since {prev}: {' and '.join(CHANGED[c] for c in changes)}. "
              "The notes direct users with installed system files to the manual installer.")
    note_file = dist/f"notes-{version}.md"
    note_file.write_text(release_notes(section, assets[0].name, f"winpoint-{version}", changes), encoding="utf-8")
    print(f"Release commit {commit}. Confirm this exact commit is on main before tagging.")
    print("Review GitHub's draft digests before publishing. No command below has run.\n")
    rel = [str(p.relative_to(G)) for p in assets]
    for line in publish_commands(version, commit, str(note_file.relative_to(G)), rel, [digest(p) for p in assets]):
        print(line)
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("bump", help="set the version in the workspace, extension, plugin and install commands")
    p.add_argument("version", type=version_arg)
    p = sub.add_parser("check", help="verify all version fields and the changelog")
    p.add_argument("version", type=version_arg, nargs="?")
    p = sub.add_parser("package", help="package the same source assets without tag or network checks")
    p.add_argument("--source", default="HEAD")
    p.add_argument("--output-dir", type=Path, default=G/"dist")
    p = sub.add_parser("build", help="prepare the four source release assets and draft publication commands")
    p.add_argument("version", type=version_arg)
    p.add_argument("--source", default=PUBLISHED, help=f"the commit to package and tag (default {PUBLISHED})")
    p.add_argument("--offline", action="store_true", help="skip git ls-remote of the tag on origin")
    args = parser.parse_args(argv)
    return {"bump": cmd_bump, "check": cmd_check, "package": cmd_package, "build": cmd_build}[args.command](args)


if __name__ == "__main__":
    # Importing validation code from an exported source tree must leave it untouched.
    sys.dont_write_bytecode = True
    sys.exit(main(sys.argv[1:]))
