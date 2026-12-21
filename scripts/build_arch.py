"""Determine the release asset suffix from the programs being packed, without executing them."""
from collections.abc import Iterable
from pathlib import Path

import install


def payload_arch(paths: Iterable[Path]) -> str:
    """All programs must be Linux ELF executables for the same target, including native GTK overrides."""
    arch = None
    for path in paths:
        with path.open("rb") as stream:
            header = stream.read(64)
        machine = int.from_bytes(header[18:20], "little")
        found = install.MACHINES.get(machine)
        elf_class = 1 if machine in (3, 40) else 2
        # ET_EXEC or ET_DYN (PIE). Exclude a 32-bit ABI with the same e_machine as a 64-bit build.
        if (not found or len(header) < (52 if elf_class == 1 else 64)
                or header[:7] != b"\x7fELF" + bytes((elf_class, 1, 1))
                or int.from_bytes(header[16:18], "little") not in (2, 3)):
            raise SystemExit(install.t("badTable", file=path))
        if arch and arch != found:
            raise SystemExit(install.t("badTable", file=f"{path} ({found} != {arch})"))
        arch = found
    if not arch:
        raise ValueError("Empty binary list")
    return arch
