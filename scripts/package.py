#!/usr/bin/env python3
"""Developer shortcut for the same source-only packaging used by tools/release.py build.

The first argument is the Git checkout, as passed by scripts/package.sh. This
command neither compiles anything nor creates a tag or contacts GitHub.
"""

import argparse
import os
from pathlib import Path
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--lang", choices=("nl", "en"), default=os.environ.get("WIN11_LANG", "nl"))
    parser.add_argument("--source", default="HEAD")
    args = parser.parse_args()
    root = args.root.resolve()
    target = os.environ.get("WIN11_PACKAGE_DIR") or str(root/"dist")
    os.environ["WIN11_LANG"] = args.lang
    os.execv(sys.executable, [sys.executable, "-B", str(root/"tools/release.py"), "package",
                              "--source", args.source, "--output-dir", target])


if __name__ == "__main__":
    main()
