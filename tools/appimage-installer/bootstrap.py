import argparse
import hashlib
import http.client
import io
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.parse
import urllib.request

LATEST = "https://api.github.com/repos/roboburr/WinPoint/releases/latest"
RELEASES = "https://github.com/roboburr/WinPoint/releases"
NL = next((os.environ[k] for k in ("LC_ALL", "LC_MESSAGES", "LANG") if os.getenv(k)), "").lower().startswith("nl")


def tr(nl, en):
    return nl if NL else en


def require(ok, nl, en):
    if not ok:
        raise ValueError(tr(nl, en))


def elf_arch(executable):
    """Read the ABI of an ELF64 little-endian executable or PIE without running it."""
    with executable.open("rb") as stream:
        header = stream.read(64)
    if (len(header) != 64 or header[:7] != b"\x7fELF\x02\x01\x01"
            or int.from_bytes(header[16:18], "little") not in (2, 3)):
        return None
    return {62: "x86_64", 183: "aarch64"}.get(int.from_bytes(header[18:20], "little"))


def native_arch():
    machine = platform.machine()
    arch = "aarch64" if machine == "arm64" else machine
    require(platform.system() == "Linux" and arch in ("x86_64", "aarch64")
            and elf_arch(Path("/proc/self/exe")) == arch,
            "WinPoint vereist Linux op x86-64 of ARM64.", "WinPoint requires Linux on x86-64 or ARM64.")
    return arch


def environment():
    native_arch()
    require(os.geteuid() != 0 and sys.stdin.isatty(),
            "Open een terminal als gewone gebruiker en voer de opdracht uit zonder sudo.",
            "Run the command in a terminal as a regular user without sudo.")
    require(sys.version_info >= (3, 11) and hasattr(tarfile, "data_filter"),
            "Werk de systeemversie van Python 3 bij.", "Update your system Python 3.")
    system = platform.freedesktop_os_release()
    session = os.getenv("XDG_SESSION_TYPE", "").lower()
    require(session in ("", "wayland") and os.getenv("WAYLAND_DISPLAY"),
            "Open de terminal in een Wayland-sessie.", "Open the terminal in a Wayland session.")
    if system.get("ID") == "ubuntu":
        desktop = set(os.getenv("XDG_CURRENT_DESKTOP", "").lower().split(":"))
        require(system.get("VERSION_ID") in ("26.04", "26.10") and Path("/usr/bin/gnome-shell").is_file()
                and desktop.intersection(("gnome", "ubuntu", "winpoint")) and not os.getenv("HYPRLAND_INSTANCE_SIGNATURE"),
                "Gebruik Ubuntu 26.04 of 26.10 met GNOME op Wayland.",
                "Use Ubuntu 26.04 or 26.10 with GNOME on Wayland.")
        return []
    require(Path("/etc/arch-release").is_file()
            and os.getenv("HYPRLAND_INSTANCE_SIGNATURE") and shutil.which("hyprctl")
            and (shutil.which("Hyprland") or shutil.which("hyprland")),
            "Gebruik Ubuntu 26.04 of 26.10 met GNOME, of een compatibele Arch- of Omarchy-sessie met Hyprland.",
            "Use Ubuntu 26.04 or 26.10 with GNOME, or a compatible Arch or Omarchy session with Hyprland.")
    return ["--hyprland"]


class SecureRedirect(urllib.request.HTTPRedirectHandler):
    max_redirections = 5

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urllib.parse.urlsplit(newurl)
        require(req.full_url != LATEST and target.scheme == "https" and target.hostname in
                ("github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com",
                 "github-releases.githubusercontent.com"),
                "Onverwachte omleiding van GitHub.", "Unexpected GitHub redirect.")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url, limit, digest=None, output=None):
    target = output if output is not None else io.BytesIO()
    request = urllib.request.Request(url, headers={"User-Agent": "WinPoint-Installer", "Accept-Encoding": "identity"})
    checksum, count = hashlib.sha256(), 0
    deadline = time.monotonic() + 600
    with urllib.request.build_opener(SecureRedirect()).open(request, timeout=30) as response:
        length = response.headers.get("Content-Length")
        require(response.status == 200 and (length is None or 0 < int(length) <= limit),
                "Onverwachte downloadgrootte of HTTP-status.", "Unexpected download size or HTTP status.")
        while True:
            if time.monotonic() > deadline:
                raise TimeoutError(tr("Download duurde te lang.", "Download timed out."))
            chunk = response.read1(min(256 * 1024, limit + 1 - count))
            if not chunk:
                break
            count += len(chunk)
            require(count <= limit, "Download te groot.", "Download too large.")
            checksum.update(chunk)
            target.write(chunk)
    require(count and (length is None or count == int(length)) and (not digest or count == limit),
            "Onvolledige download.", "Incomplete download.")
    require(not digest or checksum.hexdigest() == digest,
            "De SHA-256-controle is mislukt.", "SHA-256 verification failed.")
    if output is None:
        return target.getvalue()


def release():
    native_arch()
    data = json.loads(download(LATEST, 2 << 20))
    tag = data.get("tag_name") if isinstance(data, dict) else None
    require(isinstance(tag, str) and re.fullmatch(r"v(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}", tag)
            and data.get("draft") is False and data.get("prerelease") is False
            and data.get("html_url") == f"{RELEASES}/tag/{tag}" and isinstance(data.get("assets"), list),
            "Geen geldige stabiele WinPoint-versie gevonden.", "No valid stable WinPoint release found.")

    def asset(name, maximum):
        matches = [a for a in data["assets"] if isinstance(a, dict) and a.get("name") == name]
        a = matches[0] if len(matches) == 1 else {}
        size, digest = a.get("size"), a.get("digest")
        url = f"{RELEASES}/download/{tag}/{name}"
        require(a.get("state") == "uploaded" and a.get("browser_download_url") == url
                and type(size) is int and 0 < size <= maximum
                and isinstance(digest, str) and re.fullmatch("sha256:[0-9a-f]{64}", digest),
                f"Ontbrekend of ongeldig bestand {name}.", f"Missing or invalid file {name}.")
        return url, size, digest[7:]

    top = f"winpoint-{tag[1:]}"
    name = f"{top}-source.tar.gz"
    require(any(isinstance(a, dict) and a.get("name") == name for a in data["assets"]),
            f"WinPoint {tag} heeft nog geen bronpakket. Probeer het later opnieuw.",
            f"WinPoint {tag} has no source package yet. Please try again later.")
    archive = asset(name, 256 << 20)
    check = download(*asset(name + ".sha256", 4096))
    require(check == f"{archive[2]}  {name}\n".encode(),
            "De controlesom wijkt af van GitHub.", "The published checksum disagrees with GitHub.")
    return top, archive


def unpack(archive, root):
    root.mkdir()

    def members(bundle):
        seen, links = set(), set()
        total = 0
        for member in bundle:
            path = PurePosixPath(member.name)
            total += member.size
            require(path.parts[:1] == (root.name,) and ".." not in path.parts and path not in seen
                    and not any(p in links for p in path.parents) and len(seen) < 100000
                    and member.size >= 0 and total <= 1 << 30 and (member.isfile() or member.isdir() or member.issym()),
                    "Onveilig of te groot archief.", "Unsafe or oversized archive.")
            # Source releases must not silently take a precompiled installer path.
            require(not (set(path.parts[1:]) & {"prebuilt", "target", ".git", "__pycache__"})
                    and path.parts[1:2] != ("bin",)
                    and path.suffix.lower() not in {".appimage", ".pyc", ".o", ".a", ".rlib", ".dll", ".exe", ".compiled"}
                    and not re.search(r"\.so(?:\.\d+)*$", path.name),
                    "Dit is geen WinPoint-bronpakket.", "This is not a WinPoint source package.")
            seen.add(path)
            if len(path.parts) == 1:
                require(member.isdir(), "Ongeldige hoofdmap.", "Invalid release directory.")
                continue
            if member.issym():
                links.add(path)
            yield member.replace(name=path.relative_to(root.name).as_posix())

    def checked(member, destination):
        safe = tarfile.data_filter(member, destination)
        # Python 3.14 normalises "./icon.svg". WinPoint verifies the exact target in its icon manifest.
        if member.issym() and member.linkname == "./" + safe.linkname:
            safe = safe.replace(linkname=member.linkname)
        return safe

    with tarfile.open(archive, "r:gz", errorlevel=2) as bundle:
        bundle.extractall(root, members=members(bundle), filter=checked)
    installer = root / "scripts/install.sh"
    require(installer.is_file() and not installer.is_symlink() and os.access(installer, os.X_OK),
            "Het installatieprogramma ontbreekt of is niet uitvoerbaar.", "The installer is missing or not executable.")
    # Verify the source layout before starting even the unprivileged installer.
    import tomllib
    required = ("scripts/build-source.py", "scripts/build.sh", "scripts/install.py",
                "Cargo.toml", "Cargo.lock", "native/Cargo.toml", "native/Cargo.lock",
                "extension/metadata.json", "SOURCE.json")
    for name in required:
        src = root / name
        require(not (root / name.split("/")[0]).is_symlink() and not src.is_symlink()
                and src.is_file() and src.stat().st_size,
                f"Het bronpakket mist een geldig bestand {name}.",
                f"The source package lacks a valid {name} file.")
    version = root.name.removeprefix("winpoint-")
    manifest, cargo = root / "SOURCE.json", root / "Cargo.toml"
    require(manifest.stat().st_size <= 4096 and cargo.stat().st_size <= (256 << 10),
            "Ongeldige brongegevens.", "Invalid source metadata.")
    try:
        meta = json.loads(manifest.read_bytes())
        version_in_cargo = tomllib.loads(cargo.read_text(encoding="utf-8"))["workspace"]["package"]["version"]
        valid = (isinstance(meta, dict) and meta.keys() == {"version", "commit"}
                 and meta["version"] == version == version_in_cargo
                 and isinstance(meta["commit"], str) and re.fullmatch("[0-9a-f]{40}", meta["commit"]))
    except (ValueError, KeyError, TypeError, RecursionError):
        valid = False
    require(valid, "De broncode komt niet overeen met de gekozen versie.",
            "The source code does not match the selected release.")
    return installer


def installer_env():
    env = os.environ.copy()
    for key in ("WIN11_NO_SESSION", "WIN11_BUILD_DIR", "WIN11_NATIVE_BUILD_DIR", "WINPOINT_SETUP_GUI", "WINPOINT_SETUP_CANCEL_FILE"):
        env.pop(key, None)
    return env


def main():
    global NL
    parser = argparse.ArgumentParser(prog="WinPoint", allow_abbrev=False)
    parser.add_argument("--lang", choices=("nl", "en"))
    args = parser.parse_args()
    if args.lang:
        NL = args.lang == "nl"
    options = environment()
    if args.lang:
        options += ["--lang", args.lang]
    print(tr("WinPoint controleert de nieuwste versie…", "Checking the latest WinPoint release…"), flush=True)
    top, archive = release()
    print(tr("Downloaden en controleren", "Downloading and verifying"), top, f"({archive[1] / 1e6:.1f} MB)…", flush=True)
    with tempfile.TemporaryDirectory(prefix=".winpoint-", dir=Path.home()) as folder:
        package = Path(folder) / "download.tar.gz"
        with package.open("xb") as stream:
            download(*archive, output=stream)
        print(tr("Download gecontroleerd. Uitpakken…", "Download verified. Extracting…"), flush=True)
        root = Path(folder) / top
        installer = unpack(package, root)
        env = installer_env()
        print(tr("De installatie bouwt WinPoint op deze computer. Dit kan enkele minuten duren.",
                 "Setup will build WinPoint on this computer. This may take several minutes."), flush=True)
        status = subprocess.run([installer, *options], cwd=root, env=env).returncode
        return status if status >= 0 else 128 - status


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
    except (OSError, EOFError, ValueError, tarfile.TarError, http.client.HTTPException, RuntimeError) as error:
        print(tr("Installatie gestopt.", "Installation stopped."), error, file=sys.stderr)
        sys.exit(1)
