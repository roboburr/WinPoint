# WinPoint Setup from source

The same `WinPoint-Installer.sh` works on supported x86-64 and ARM64 Linux desktops. Run it as your normal user. If your file manager opens scripts as text, open a terminal in the download folder and use `sh ./WinPoint-Installer.sh`. You can add `--lang nl` or `--lang en`.

The script contains the GTK 4 wizard’s C source, the Python download verifier and installation supervisor, the project license and a PNG logo. The directory name is historical. The graphical installer no longer distributes an AppImage, a bundled runtime or a compiled setup program.

## What happens on your computer

1. The launcher checks your system and Wayland session. It looks for a C compiler, GTK 4 development files, pkg-config, Bash and the terminal headers. If necessary, it previews a package plan with APT or pacman and asks for permission. On Ubuntu, setup lists any necessary dependency updates before you approve them. On Arch, it only adds missing packages. Both paths reject removals. A separate system prompt authorizes the package manager. Declining stops setup.
2. Setup compiles the small wizard as your own user in a private temporary folder under your home directory. The folder is removed on exit. The wizard can request Python 3 if it is missing.
3. When you select **Install**, the wizard retrieves the latest stable source archive and checksum. It checks them against the release metadata and validates the archive structure and version. Both supported CPUs use the same source. If that release has no source package, the wizard stops.
4. The verified `scripts/install.sh` builds WinPoint locally and then installs it. Missing system build tools may need administrator approval. **Show details** displays the build output. Cancelling during a build asks the compiler supervisor to stop. If a package transaction is already running, it finishes first. Once installation starts, the wizard waits for the real result.

On a system without a supported graphical permission prompt, use the terminal installer from winpoint.nl. The terminal route uses the same source verification and skips building this wizard.

## Maintainers

From a checkout or unpacked source release, assemble the portable launcher with

```sh
python3 -I -B tools/appimage-installer/package-source.py --output dist/WinPoint-Installer.sh
```

This produces the shell script and a matching `.sha256` file without building any executable. The template is `source-launcher.sh`. It reuses the platform checks and package planner from `tools/quickinstall/install.sh`. Keep that file’s Python here-document identical to `bootstrap.py`. The generator checks both copies.

The generated script supports `--help` without building anything. `--self-test` compiles the wizard with existing system tools and checks its local resources without opening a window, installing packages, or contacting GitHub.
