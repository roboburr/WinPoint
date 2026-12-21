# WinPoint Setup

WinPoint Setup is a GTK 4 wizard built separately for x86-64 and ARM64. It opens with system GTK 4. On supported Wayland desktops, if /usr/bin/python3 or its required standard-library modules are missing, it offers to install Python 3 and new dependencies via APT or pacman. This separate step requires your consent and system authorization. The wizard refuses plans that would upgrade existing packages. You can close the wizard before installing WinPoint. Python remains installed for all users. It downloads the current stable WinPoint release only after confirmation, verifies the archive and calls its terminal installer. It does not contain the desktop package itself.

The launcher keeps the desktop environment intact. It reports startup failures to stderr and tries a graphical message if zenity, kdialog or notify-send is available. The program itself is unprivileged. Only the system package manager runs via pkexec for the optional Python step. The installer inside the verified release handles its own permissions.

The source originates from the [WinPoint installer branch at 46b8990](https://github.com/roboburr/WinPoint/tree/46b899048d53b182c54267eb4d69d9ca0e632c96/tools/appimage-installer). The bundled Python verifier must match the one in [the quick installer](../../quickinstall/install.sh). Setup checks release metadata, the matching SHA-256 file and the ELF architecture of the binaries before it runs a release installer. Until a stable release includes a native ARM64 package, an ARM64 install stops with a clear message. The development workflow does not publish releases or deploy to the website.

## Rebuild

The [ARM64 development workflow](../../../.github/workflows/arm64-installer.yml) builds the GUI on native Ubuntu 26.04 ARM64. It pins appimagetool by SHA-256 and compiles the patched Type 2 runtime from source. The build host, runtime, packaging tool, wizard and output must use the same architecture. Only the GUI, backend, bootstrap, AppRun, desktop metadata, WinPoint icon and licence information ship. Screenshots, mocks and CI scripts are outside the AppDir.

Run the graphical installer from a supported Wayland desktop. Make the downloaded file executable in its file properties. The custom Type 2 runtime tries FUSE first. If mounting fails before the wizard starts, it runs from a private temporary directory and removes that directory when the installer exits. No terminal command is required. The explicit extraction command remains available for diagnostics. See [runtime/README.md](../runtime/README.md) for the patch and rebuild instructions.

```bash
chmod +x ./WinPoint-Installer-aarch64.AppImage
./WinPoint-Installer-aarch64.AppImage --appimage-extract-and-run
```

The `--self-test` mode checks files without opening a desktop. The X11 test deliberately triggers a real unsupported-session warning. The second Ubuntu screenshot uses only an isolated copy with an inert backend replacement. Neither test runs the real installer.
