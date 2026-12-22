#!/usr/bin/env python3
"""Build one WinPoint acrylic variant against the installed x86-64 or ARM64 Hyprland SDK.

Use the same WinPoint checkout in two clean, signed package environments with
base-devel, cmake, pkgconf, hyprland, pango, libei, libglvnd and python installed.
This tool never changes the repositories or installs packages.

Arch with the standard Arch repositories
    python3 tools/build-hyprland-plugin.py /out/arch

Official Omarchy stable with [omarchy] before [core] and [extra], using the
matching stable mirror and Omarchy keyring
    python3 tools/build-hyprland-plugin.py /out/omarchy

For a pinned target, pass --expect-version with the full pacman version and
--expect-sha256 with the target's /usr/bin/Hyprland digest. These outputs
are for local SDK checks only. Releases ship the plugin source and compile it
on the target machine against its own Hyprland installation.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "host/data/hyprland/acrylic-plugin"
COMPOSITOR = Path("/usr/bin/Hyprland")
HEADER = Path("/usr/include/hyprland/src/version.h")
sys.path.insert(0, str(ROOT / "scripts"))
import install


def query(*args):
    return subprocess.check_output(args, text=True, env=dict(os.environ, LC_ALL="C")).strip()


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def sdk_metadata(args, version):
    pc = Path(query("pkg-config", "--variable=pcfiledir", "hyprland")) / "hyprland.pc"
    for path in (COMPOSITOR, HEADER, pc):
        if query("pacman", "-Qqo", path) != "hyprland":
            raise SystemExit(f"{path} must belong to the installed hyprland package")
    package = query("pacman", "-Q", "hyprland").split()[1]
    if query("pkg-config", "--modversion", "hyprland") != package.split("-")[0]:
        raise SystemExit(f"Hyprland SDK does not match package {package}")
    digest = sha256(COMPOSITOR)
    if args.expect_version and args.expect_version != package:
        raise SystemExit(f"Unexpected Hyprland package version {package}")
    if args.expect_sha256 and args.expect_sha256.lower() != digest:
        raise SystemExit(f"Unexpected Hyprland executable SHA-256 {digest}")

    # Mirror PluginAPI.hpp's __hyprland_api_get_client_hash using version.h.
    defines = dict(re.findall(r'^#define\s+(\w+)\s+"([^"]+)"', HEADER.read_text(), re.M))
    components = (("aq", "AQUAMARINE"), ("hu", "HYPRUTILS"), ("hg", "HYPRGRAPHICS"),
                  ("hc", "HYPRCURSOR"), ("hlg", "HYPRLANG"))
    try:
        commit = defines["GIT_COMMIT_HASH"]
        api = commit + "".join(f"_{tag}_{defines[name + '_VERSION'].rsplit('.', 1)[0]}"
                               for tag, name in components)
    except KeyError as exc:
        raise SystemExit(f"Missing SDK definition {exc} in {HEADER}") from exc
    return dict(schema=1, arch=platform.machine(), plugin_version=version, hyprland_version=package,
                hyprland_executable_sha256=digest, hyprland_commit=commit, api_hash=api)


def build(args):
    dest = args.output.absolute()
    if dest.exists() or dest.is_symlink():
        raise SystemExit(f"Choose a new output directory, {dest} already exists")
    version = install.bundle_version(ROOT)
    source = (SOURCE / "main.cpp").read_text()
    if not version or not re.search(r'return\s*\{\s*"winpoint-acrylic",[^}]*"' + re.escape(version) + r'"\s*\}', source):
        raise SystemExit("Plugin version in main.cpp must match the workspace version in Cargo.toml")
    info = sdk_metadata(args, version)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        build_dir = Path(tmp) / "build"
        subprocess.run(["cmake", "-S", SOURCE, "-B", build_dir], check=True)
        subprocess.run(["cmake", "--build", build_dir, "--target", "winpoint-acrylic", "--parallel", "2"], check=True)
        plugin = build_dir / "winpoint-acrylic.so"
        deps = query("ldd", plugin)
        if "not found" in deps:
            raise SystemExit(f"Unresolved plugin dependencies\n{deps}")
        symbols = query("nm", "-D", "--defined-only", plugin)
        missing = {"pluginInit", "pluginExit", "pluginAPIVersion"} - set(symbols.split())
        if missing:
            raise SystemExit(f"Missing plugin exports {sorted(missing)}")
        info["plugin_sha256"] = sha256(plugin)
        staging = Path(tmp) / "variant"
        staging.mkdir()
        plugin.rename(staging / plugin.name)
        metadata = json.dumps(info, indent=2)
        (staging / "metadata.json").write_text(metadata + "\n")
        built = staging / plugin.name
        with built.open("rb") as stream:
            header = stream.read(64)
        machine = {"x86_64": 62, "aarch64": 183}.get(platform.machine())
        if (len(header) != 64 or header[:7] != b"\x7fELF\x02\x01\x01" or
                int.from_bytes(header[16:18], "little") != 3 or
                int.from_bytes(header[18:20], "little") != machine or
                sha256(built) != info["plugin_sha256"]):
            raise SystemExit(f"Local plugin verification failed\n{metadata}")
        staging.rename(dest)
        print(metadata)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("output", type=Path, help="New directory for one plugin and metadata.json")
    parser.add_argument("--expect-version", help="Required Hyprland package version including pkgrel")
    parser.add_argument("--expect-sha256", help="Required SHA-256 of /usr/bin/Hyprland")
    try:
        build(parser.parse_args())
    except (OSError, subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
