<p align="center">
  <img src="logo-circle.png" width="72" alt="">
</p>

<h1 align="center">WinPoint</h1>

<p align="center">
  <strong>A Windows 11 style desktop for GNOME, in Rust and GTK 4</strong>
</p>

<p align="center">
  <a href="https://github.com/roboburr/WinPoint/releases/latest"><img src="https://img.shields.io/github/v/release/roboburr/WinPoint" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="Licence: MIT"></a>
  <img src="https://img.shields.io/badge/GNOME-50%20%7C%2051-4A86CF?logo=gnome&logoColor=white" alt="GNOME 50 | 51">
  <img src="https://img.shields.io/badge/Ubuntu-26.04%20%7C%2026.10-E95420?logo=ubuntu&logoColor=white" alt="Ubuntu 26.04 | 26.10"><br><br>
  <a href="#video">Video</a> · <a href="#screenshots">Screenshots</a> · <a href="#features">Features</a> · <a href="#install">Install</a> · <a href="#build-from-source">Build</a> · <a href="README.nl.md">Nederlands</a>
</p>

WinPoint gives GNOME 50 and 51 a Windows 11 style taskbar, Start menu, quick settings, notification centre and desktop, plus its own File Explorer, Settings and Task Manager. A GNOME Shell extension fits it into GNOME; the rest is native GTK 4 and Rust.

<p align="center">
  <img src="docs/screenshots/start.png" width="860" alt="WinPoint on GNOME 50: Start open above the taskbar, over the Lotus wallpaper">
</p>

## Video

<p align="center">
  <a href="https://www.youtube.com/watch?v=JrkwW5MY8tM"><img src="https://img.youtube.com/vi/JrkwW5MY8tM/maxresdefault.jpg" width="720" alt="Video: WinPoint 1.0, a Windows 11 style desktop for Linux (YouTube, one minute)"></a><br>
  <sub>▶ <a href="https://www.youtube.com/watch?v=JrkwW5MY8tM">Watch WinPoint 1.0 in one minute on YouTube</a></sub>
</p>

## Screenshots

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/desktop.png" width="100%" alt="The desktop with icons and the taskbar"><br><sub><b>Desktop</b> with icons and the taskbar</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/winx.png" width="100%" alt="The Win+X menu above the Start button"><br><sub><b>Win+X menu</b>: right-click Start</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/quick-settings.png" width="100%" alt="Quick settings flyout"><br><sub><b>Quick settings</b></sub></td>
    <td align="center"><img src="docs/screenshots/notifications.png" width="100%" alt="Notification centre and calendar"><br><sub><b>Notifications and calendar</b></sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/task-view.png" width="100%" alt="Task View with three windows"><br><sub><b>Task View</b>: Alt+Tab</sub></td>
    <td align="center"><img src="docs/screenshots/explorer.png" width="100%" alt="File Explorer on the home folder"><br><sub><b>File Explorer</b> with tabs</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/settings.png" width="100%" alt="Settings, Personalisation page"><br><sub><b>Settings</b>: Personalisation</sub></td>
    <td align="center"><img src="docs/screenshots/task-manager.png" width="100%" alt="Task Manager, Performance page"><br><sub><b>Task Manager</b>: Performance</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/calendar.png" width="100%" alt="Calendar app, month view"><br><sub><b>Calendar</b>: month view</sub></td>
    <td align="center"><img src="docs/screenshots/light.png" width="100%" alt="Start in the light theme"><br><sub><b>Light theme</b></sub></td>
  </tr>
</table>

## Features

- **Taskbar**: pinned and running apps with grouping and jump lists, tray icons, clock, centred or left aligned, optional auto-hide. With more than one display, each display gets its own taskbar with the apps open on it, as in Windows 11.
- **Start**: pinned apps, All apps, recommended files, and search over apps, settings, files and the web.
- **Quick settings**: Wi-Fi, Bluetooth, flight mode, night light, dark mode, do not disturb, brightness, volume and media controls.
- **Notification centre** with pop-up toasts and a month calendar.
- **Win+X menu** and **Task View**.
- **Desktop** with This PC, Recycle Bin, your files, context menus, rename and drag.
- **Frosted glass** from GNOME Shell's own blur, and Windows 11 caption buttons for your other GTK apps.
- **Apps**: File Explorer (also the Open and Save dialog for apps that use the desktop portal), Settings, Task Manager, Alles (instant file search, modelled on [Everything](https://www.voidtools.com/) by voidtools), Disks, Default apps, App Installer (AppImage, DEB, Flatpak, Snap) and Calendar.
- **Dutch and English**, switchable at any time, separate from GNOME's language.
- **Shortcuts**: the Windows key opens Start, Alt+Tab Task View and Ctrl+Alt+Delete Task Manager.

Settings includes GNOME-backed display, sound, mouse, touchpad, keyboard, accessibility, networking, accounts and privacy controls in Windows-style pages. Changes follow GNOME's managed-setting rules; optional controls appear only when their hardware or service is available.

## Requirements

- A Wayland session on Ubuntu 26.04 LTS (GNOME Shell 50), Ubuntu 26.10 (GNOME Shell 51) or Omarchy 4.6.1 (Hyprland 0.57.2-12.1), on x86-64 or ARM64.
- Internet access for dependencies, free space for the build and permission to add missing system packages. WinPoint uses Python 3.11 or newer, Rust 1.92 or newer, Cargo and development files for GTK 4.22 or newer. The setup wizard uses Python with PyGObject and GTK 4, which Ubuntu installs by default. Without them, setup builds its wizard with a C compiler.
- FFmpeg enables video thumbnails. App Installer can use PackageKit, Flatpak and snapd.

## Install

Download [the latest release](https://github.com/roboburr/WinPoint/releases/latest). If you already use WinPoint, read the [one-time upgrade instructions](#update) first.

Both processors use the same source files. Run setup as a regular user and approve any system package changes when prompted. The first local build can take considerable time and several GiB of disk space.

- For **graphical setup**, download `WinPoint-Installer.sh`. In WinPoint 1.0.0 or later, double-click the script in File Explorer and choose **Run**. In older WinPoint versions, download the source-only [WinPoint Setup shortcut](https://winpoint.nl/WinPoint-Installer.desktop), open it in File Explorer and choose **Allow launching**. For a first installation on Ubuntu, right-click the script in Files, choose **Properties** and turn on **Executable as Program**. Then right-click it and choose **Run as a Program**. You can also run `sh ./WinPoint-Installer.sh` in a terminal in its folder. The wizard opens straight away and installs nothing yet. Select **Install** to download and build WinPoint. Setup then asks once for permission to add the build packages.
- For **terminal setup**, run `sh ./install.sh` in the folder containing the [standalone script](tools/quickinstall/install.sh). Both setup scripts verify the latest stable source archive against GitHub’s SHA-256 digest and the release checksum.
- For **manual setup**, download the `winpoint-<version>-source.tar.gz` asset and its `.sha256` file. GitHub’s automatic archives lack `SOURCE.json`. Use `sha256sum -c` with the checksum file before extracting. The example below follows the version in this checkout. Use the command from the release notes for your download.

```bash
cd "$(xdg-user-dir DOWNLOAD)" && tar -xzf winpoint-1.0.12-source.tar.gz && ./winpoint-1.0.12/scripts/install.sh
```

**On Omarchy**, choose **Start WinPoint** when setup finishes or open **WinPoint startup** in the app menu. In **Settings › Apps › Startup** you can change whether WinPoint starts at sign-in. Sign out and back in to apply that setting.

**On Ubuntu**, the installer puts WinPoint in `~/.local` and adds **WinPoint** to the login screen. Sign out and choose **WinPoint** using the gear at the bottom right. Choose **Ubuntu** there to use your usual desktop and dock.

Setup follows your system language and region. Change the language later in **Settings › Time & language › Language & region**.

### Build time and storage

The source installer chooses one to six parallel jobs based on the CPUs available to the process and available RAM. It budgets about 3 GiB per job and leaves 1.5 GiB for the rest of the system when possible. This is a scheduling estimate. You can set `WIN11_BUILD_JOBS=1` to limit it to one job.

Local compilation uses the optimized release profile with link-time optimization disabled to reduce repeated linking work during updates. Compiled programs still use release optimizations and stripped symbols.

WinPoint keeps the Cargo registry, sources at stable paths and native build outputs under `$XDG_CACHE_HOME/winp-gnome/source-build` (normally `~/.cache/winp-gnome/source-build`). Updates and retries can reuse them. A full uninstall removes this dedicated cache when no build is active.

### Acrylic recovery on Omarchy

Setup compiles the Acrylic plugin against your installed Hyprland. If Hyprland changes, rejects Acrylic or stops during plugin startup, WinPoint starts with standard blur at the next sign-in. It attempts one automatic rebuild in the background. A notification tells you when the plugin is ready for the next sign-in. If the build fails, you can wait for a compatible WinPoint update. Extra title bars and mouse snapping are limited in the meantime.

Check the reason with `~/.local/bin/winpoint-hyprland --acrylic-status`. For manual recovery, even from a text console, use `~/.local/bin/winpoint-hyprland --safe-mode` to skip Acrylic or `~/.local/bin/winpoint-hyprland --retry-acrylic` to try again at your next sign-in.

## Update

**Upgrading from 0.9.50 or earlier?** Open **Settings › Update & recovery**, select **Check for updates** if needed and choose **Download and install**. WinPoint 0.9.0 and later then open the verified graphical setup. If your version has no updater or asks for a manual installation, run the new graphical installer once over your existing installation instead. Close all other WinPoint apps and choose **Pause WinPoint and install** if setup offers it. Setup pauses the taskbar while installing, and restores it if installation is cancelled or fails before migration completes. If the desktop cannot safely be paused, sign out of WinPoint and select Ubuntu at sign-in, or stop WinPoint on Omarchy with `~/.local/bin/winpoint-hyprland --off`, then retry. Sign out and back in after successful installation.

The installer moves your settings and Calendar events to the new `winp-gnome` and `winp-gnome-calendar` folders. If both old and new folders contain data, the installer stops and shows their paths. Keep both copies until you have checked their contents.

Starting with 0.9.51, check **Settings › Update & recovery** for new versions. WinPoint verifies the source archive and builds the update locally. Follow the prompt to restart WinPoint or sign out and back in. When system files or build tools need attention, run the current installer. You can turn off daily checks under **Advanced options**.

See the [changelog](CHANGELOG.md) or browse [every published release](https://winpoint.nl/changelog.html).

## Uninstall

On **Ubuntu**, sign out of WinPoint first. At the login screen, select your name, choose **Ubuntu** with the gear at the bottom right and sign in. On **Omarchy**, you can stay in Hyprland.

Open a terminal and run this command.

```bash
~/.local/bin/winpoint-uninstall
```

Enter an administrator’s password if prompted. The uninstaller removes WinPoint’s files and desktop integration. If the bar or notifications do not return on Omarchy, sign out and back in.

Your settings (`~/.config/winp-gnome`) and Calendar events (`~/.local/share/winp-gnome-calendar`) stay. To remove your personal data too, delete those folders and `~/.cache/winp-gnome`.

WinPoint 0.9.0 has no `winpoint-uninstall`. Update it first or run `./scripts/uninstall.sh` from an unpacked newer release.

## Build from source

The commands below build a Git checkout. Official source archives run their own build step automatically.

The default [stable branch](https://github.com/roboburr/WinPoint/tree/stable) provides the latest tested release source. Development and contributions target `main`. Installed WinPoint checks published stable releases for updates.

See [the release procedure](docs/RELEASING.md) for publishing and updating winpoint.nl in the same release.

For a developer build on Ubuntu, use Rust 1.92 or newer and the GTK 4 development files.

```bash
sudo apt install git build-essential pkg-config cargo libglib2.0-dev libgdk-pixbuf-2.0-dev libgtk-4-dev libwebkitgtk-6.0-dev libarchive-dev
git clone --branch main https://github.com/roboburr/WinPoint.git
cd WinPoint
cargo fetch --locked
cargo fetch --locked --manifest-path native/Cargo.toml
./scripts/build.sh --lang en
./scripts/install.sh
```

`build.sh` builds offline, so the two `cargo fetch` lines download the crates first. The programs land in `target/release`, where the installer finds them. If you set `CARGO_TARGET_DIR`, point the installer at it: `WIN11_BUILD_DIR="$CARGO_TARGET_DIR/release" ./scripts/install.sh`. For this direct developer command, `WIN11_BUILD_JOBS` defaults to two jobs.

## How it works

A GNOME Shell extension starts `winp-shell`, one GTK 4 process for the taskbar, Start, the flyouts and the desktop, and handles window placement, blur and shortcuts. A Rust backend gives it apps, settings, tray icons, notifications, sound, network, power and files over a local JSON API; every app is its own GTK 4 process. The extension runs only in the WinPoint session; your Ubuntu session doesn't load it.

Explorer's transfer engine is original Rust code under MIT, using Linux's file-descriptor-based `copy_file_range` API in bounded chunks and reusing one fallback buffer per job. It incorporates no transfer code from GPL/LGPL projects. The caller retains the existing file-ownership, conflict, cancellation and rollback checks around these operations.

Settings live in `~/.config/winp-gnome/settings.json` (defaults in [host/src/settings-defaults.json](host/src/settings-defaults.json)). Contributors: start with [native/ARCH.md](native/ARCH.md), [native/APPS.md](native/APPS.md) and [tests/gnome/README.md](https://github.com/roboburr/WinPoint/blob/main/tests/gnome/README.md), and before a pull request run `python3 -B tools/i18n/check.py` (every UI text is a Dutch/English pair) and `tests/rust-sandbox/run-tests.sh`.

## Known limitations

- The Win+X shortcut does not work yet; right-click Start for that menu.
- Hardware-specific Settings controls depend on the hardware and GNOME services available. See [Settings validation](https://github.com/roboburr/WinPoint/blob/main/notes/history/VALIDATION_SETTINGS.md) for tested coverage and remaining limits.
- App Installer has not yet been tested with real system installs.
- Password dialogs, PackageKit and NetworkManager messages and GNOME's own parts follow the system language, not WinPoint's.

## Licence

WinPoint is under the [MIT licence](LICENSE); [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) has the details and [LICENSES/](LICENSES/) the full texts. Exceptions:

- the **Win11 icon theme** by [yeyushengfan258](https://github.com/yeyushengfan258/Win11-icon-theme) (`vendor/icons/`, `vendor/icon-source/` and `vendor/ui/assets/icons/settings.svg`), which is **GPL-3.0-only** (changes in [vendor/ICON_PROVENANCE.md](vendor/ICON_PROVENANCE.md));
- the **Lotus wallpapers**, AI-generated and released under [CC0-1.0](LICENSES/CC0-1.0.txt);
- the Rust crates, which keep their own licences ([LICENSES/RUST-CRATES.md](LICENSES/RUST-CRATES.md)), and two Rust files translated from CPython (PSF-2.0).

Third-party notices and full licence texts are also available on [winpoint.nl](https://winpoint.nl/third-party-licenses.html).

WinPoint is an independent project, not affiliated with or endorsed by Microsoft. Windows and Windows 11 are trademarks of Microsoft Corporation. No Microsoft code, assets or fonts are included. Alles follows the look and search syntax of Everything by voidtools; it contains no voidtools code and is not affiliated with voidtools.
