#!/usr/bin/env python3
"""Assemble the universal, inspectable setup script without compiling or downloading anything."""
import argparse
import base64
import hashlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROJECT = HERE.parent.parent


def assemble():
    launcher = (HERE / "source-launcher.sh").read_text(encoding="utf-8")
    terminal = (HERE.parent / "quickinstall/install.sh").read_text(encoding="utf-8")
    shared = terminal.split("# BEGIN shared system checks\n", 1)[1].split("# END shared system checks\n", 1)[0]
    embedded = terminal.split("<<'WINPOINT_PY'\n", 1)[1].split("\nWINPOINT_PY\n", 1)[0] + "\n"
    if embedded != (HERE / "bootstrap.py").read_text(encoding="utf-8"):
        raise ValueError("The terminal and graphical download verifiers must match")
    if "wp_plan()" not in shared or "wp_prepare()" in shared:
        raise ValueError("Invalid system check boundaries")
    sources = []
    for path in (HERE / "wizard.py", HERE / "setup.c", HERE / "python-setup.h", HERE / "bootstrap.py", HERE / "backend.py",
                 PROJECT / "scripts" / "upgrade_pause.py"):
        name = path.name
        body = path.read_text(encoding="utf-8")
        marker = "WINPOINT_" + name.upper().replace(".", "_").replace("-", "_")
        if marker in body.splitlines() or not body.endswith("\n"):
            raise ValueError(f"Cannot encode {name} as a quoted shell here-document")
        sources.append(f"""/usr/bin/cat > "$lib/{name}" <<'{marker}' || return 1
{body}{marker}
""")
    image = base64.encodebytes((PROJECT / "logo-circle.png").read_bytes()).decode("ascii")
    sources.append(f"""/usr/bin/base64 -d > "$work/winpoint.png" <<'WINPOINT_LOGO' || return 1
{image}WINPOINT_LOGO
""")
    license_text = (PROJECT / "LICENSE").read_text(encoding="utf-8")
    fields = {
        "# @LICENSE@": "\n".join("# " + line.rstrip() if line else "#" for line in license_text.splitlines()),
        "# @CHECKS@": shared.rstrip(),
        "# @SOURCES@": "".join(sources).rstrip(),
    }
    for marker, body in fields.items():
        if launcher.count(marker) != 1:
            raise ValueError(f"Invalid source launcher marker {marker}")
        launcher = launcher.replace(marker, body)
    return launcher.encode("utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="Destination WinPoint-Installer.sh")
    output = parser.parse_args().output
    if output.name != "WinPoint-Installer.sh":
        parser.error("Use --output /path/to/WinPoint-Installer.sh")
    data = assemble()
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(data)
    output.chmod(0o755)
    checksum = f"{hashlib.sha256(data).hexdigest()}  {output.name}\n"
    output.with_name(output.name + ".sha256").write_text(checksum, encoding="ascii")
    print(checksum, end="")


if __name__ == "__main__":
    main()
