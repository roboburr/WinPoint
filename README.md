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
  <a href="#screenshots">Screenshots</a> · <a href="#features">Features</a> · <a href="#install">Install</a> · <a href="#build-from-source">Build</a> · <a href="README.nl.md">Nederlands</a>
</p>

WinPoint gives GNOME 50 and 51 a Windows 11 style taskbar, Start menu, quick settings, notification centre and desktop, plus its own File Explorer, Settings and Task Manager. A GNOME Shell extension fits it into GNOME; the rest is native GTK 4 and Rust.

<p align="center">
  <img src="docs/screenshots/start.png" width="860" alt="WinPoint on GNOME 50: Start open above the taskbar, over the Lotus wallpaper">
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

- Ubuntu 26.04 LTS (GNOME Shell 50) or Ubuntu 26.10 (GNOME Shell 51) on Wayland. Releases are built for x86-64 and ARM64.
- Official Omarchy 4.6.1 (Hyprland 0.57.2-12.1) on x86-64 and ARM64. The Acrylic plugin is selected by the exact installed Hyprland build.
- Python 3 for the installer, which checks everything else (PyGObject included) and names any missing Ubuntu package.
- Optional: FFmpeg for video thumbnails; PackageKit, Flatpak or snapd for App Installer.

## Install

The [graphical WinPoint installer](https://winpoint.nl/#get) checks your system and downloads the latest stable release. Choose the AppImage for your processor. On Omarchy, click Start WinPoint when setup finishes. The [terminal installer](https://winpoint.nl/#get) automatically chooses the native architecture.

Download `winpoint-<version>-linux-x86_64.tar.gz` or `winpoint-<version>-linux-aarch64.tar.gz` from the [latest release](https://github.com/roboburr/WinPoint/releases/latest) into your Downloads folder, open a terminal and paste this line (the release notes have it for that release):

```bash
cd "$(xdg-user-dir DOWNLOAD)" && tar -xzf winpoint-0.9.48-linux-$(uname -m).tar.gz && ./winpoint-0.9.48/scripts/install.sh
```

**On Omarchy**, open **WinPoint startup** in the app menu or go to **Settings › Apps › Startup**. Choose whether WinPoint starts when you sign in. Sign out and back in to apply the change. The same switch restores your regular Omarchy desktop.

**On Ubuntu**, the installer puts WinPoint in your home folder (`~/.local`) and adds **WinPoint** to the login screen, next to Ubuntu. It asks for your password once; an account that isn't an administrator needs an administrator's password. Then sign out: WinPoint starts at the next sign-in. Your Ubuntu session keeps its own look and dock; pick **Ubuntu** with the gear at the bottom right of the login screen to use it.

The installer picks Dutch or English from your system's language and region. Change it any time in **Settings › Time & language › Language & region**.

### Acrylic recovery on Omarchy

The installer checks your exact Hyprland build and uses a matching plugin or builds one locally. It may ask permission to install missing build tools, even with a matching plugin. This prepares WinPoint for future Hyprland updates.

If Hyprland changes, rejects Acrylic or stops during plugin startup, WinPoint starts with standard blur at the next sign-in. It attempts one automatic rebuild in the background. A notification tells you when the plugin is ready for the next sign-in. If the build fails, you can wait for a compatible WinPoint update. Extra title bars and mouse snapping are limited in the meantime.

You can check the reason with `~/.local/bin/winpoint-hyprland --acrylic-status`. For manual recovery, even from a text console, use `~/.local/bin/winpoint-hyprland --safe-mode` to skip Acrylic or `~/.local/bin/winpoint-hyprland --retry-acrylic` to try again at your next sign-in. To explicitly request a local build during installation, use `./scripts/install.sh --hyprland --rebuild-acrylic` from the unpacked release.

## Update

The latest release is **[WinPoint 0.9.48](https://github.com/roboburr/WinPoint/releases/tag/v0.9.48)** with native ARM64 and x86-64 downloads. WinPoint was tested on the official Omarchy 4.6.1 ARM64 ISO and after its available stable updates. Acrylic selects the matching Hyprland build and can rebuild locally on updates. The Start menu also fits shorter and scaled screens. Sign out and back in after updating. See the [changelog](CHANGELOG.md#0948) for details.

WinPoint checks GitHub once a day and tells you when a new release is out. Click **Download and install** in **Settings › Update & recovery**: WinPoint downloads it, checks it against GitHub's checksum and installs it, keeping your settings. Then restart WinPoint or sign out and back in, as the page says. Automatic checks can be turned off under **Advanced options**; installing a newer release by hand with the line above works too.

To check now, open **Settings › Update & recovery › Check for updates**. Version 0.9.48 is offered to earlier releases and the unpublished 0.9.1 development version. The download includes all 19 programs and the GNOME extension. Installing the update leaves running programs in place; the page tells you when to restart WinPoint or sign out to use the new components.

The complete [changelog](https://winpoint.nl/changelog.html) is also available on winpoint.nl.

## Uninstall

On **Ubuntu**, sign out of WinPoint first. At the login screen, select your name, choose **Ubuntu** with the gear at the bottom right and sign in. On **Omarchy**, you can stay in Hyprland.

Open a terminal and run this command.

```bash
~/.local/bin/winpoint-uninstall
```

Enter an administrator’s password if prompted. The uninstaller removes WinPoint’s files and desktop integration. If the bar or notifications do not return on Omarchy, sign out and back in.

Your settings (`~/.config/win11-gnome`) and Calendar events (`~/.local/share/win11-gnome-calendar`) stay. To remove your personal data too, delete those folders and `~/.cache/win11-gnome`.

WinPoint 0.9.0 has no `winpoint-uninstall`. Update it first or run `./scripts/uninstall.sh` from an unpacked newer release.

## Build from source

The current source is on **`main`**. Releases use tags such as `v0.9.11`; temporary work branches are removed after integration.

See [the release procedure](docs/RELEASING.md) for publishing and updating winpoint.nl in the same release.

You need Rust 1.92 or newer (Ubuntu's `cargo` package is new enough) and the GTK 4 development files:

```bash
sudo apt install git build-essential pkg-config cargo libglib2.0-dev libgdk-pixbuf-2.0-dev libgtk-4-dev libarchive13t64
git clone https://github.com/roboburr/WinPoint.git
cd WinPoint
cargo fetch --locked
cargo fetch --locked --manifest-path native/Cargo.toml
./scripts/build.sh --lang en
./scripts/install.sh
```

`build.sh` builds offline, so the two `cargo fetch` lines download the crates first. The programs land in `target/release`, where the installer finds them. If you set `CARGO_TARGET_DIR`, point the installer at it: `WIN11_BUILD_DIR="$CARGO_TARGET_DIR/release" ./scripts/install.sh`. `WIN11_BUILD_JOBS` sets the number of parallel build jobs (default 2).

## How it works

A GNOME Shell extension starts `win11-shell`, one GTK 4 process for the taskbar, Start, the flyouts and the desktop, and handles window placement, blur and shortcuts. A Rust backend gives it apps, settings, tray icons, notifications, sound, network, power and files over a local JSON API; every app is its own GTK 4 process. The extension runs only in the WinPoint session; your Ubuntu session doesn't load it.

Explorer's transfer engine is original Rust code under MIT, using Linux's file-descriptor-based `copy_file_range` API in bounded chunks and reusing one fallback buffer per job. It incorporates no transfer code from GPL/LGPL projects. The caller retains the existing file-ownership, conflict, cancellation and rollback checks around these operations.

Settings live in `~/.config/win11-gnome/settings.json` (defaults in [host/src/settings-defaults.json](host/src/settings-defaults.json)). Contributors: start with [native/ARCH.md](native/ARCH.md), [native/APPS.md](native/APPS.md) and [tests/gnome/README.md](tests/gnome/README.md), and before a pull request run `python3 -B tools/i18n/check.py` (every UI text is a Dutch/English pair) and `tests/rust-sandbox/run-tests.sh`.

## Known limitations

- The Win+X shortcut does not work yet; right-click Start for that menu.
- Hardware-specific Settings controls depend on the hardware and GNOME services available. See [Settings validation](VALIDATION_SETTINGS.md) for tested coverage and remaining limits.
- App Installer has not yet been tested with real system installs.
- Password dialogs, PackageKit and NetworkManager messages and GNOME's own parts follow the system language, not WinPoint's.

## Licence

WinPoint is under the [MIT licence](LICENSE); [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) has the details and [LICENSES/](LICENSES/) the full texts. Exceptions:

- the **Win11 icon theme** by [yeyushengfan258](https://github.com/yeyushengfan258/Win11-icon-theme) (`vendor/icons/`, `vendor/icon-source/` and `vendor/ui/assets/icons/settings.svg`), which is **GPL-3.0-only** (changes in [vendor/ICON_PROVENANCE.md](vendor/ICON_PROVENANCE.md));
- the **Lotus wallpapers**, AI-generated and released under [CC0-1.0](LICENSES/CC0-1.0.txt);
- the Rust crates, which keep their own licences ([LICENSES/RUST-CRATES.md](LICENSES/RUST-CRATES.md)), and two Rust files translated from CPython (PSF-2.0).

Third-party notices and full licence texts are also available on [winpoint.nl](https://winpoint.nl/third-party-licenses.html).

WinPoint is an independent project, not affiliated with or endorsed by Microsoft. Windows and Windows 11 are trademarks of Microsoft Corporation. No Microsoft code, assets or fonts are included. Alles follows the look and search syntax of Everything by voidtools; it contains no voidtools code and is not affiliated with voidtools.
