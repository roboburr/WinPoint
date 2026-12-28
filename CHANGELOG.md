# Changelog

What changed in each release of WinPoint, newest first. `tools/release.py` takes a release’s notes from its
section here.

## Unreleased

## 1.0.15

2026-12-28

- **New WinPoint tab in Settings for per-app GPU/CPU rendering.** Open **Settings › WinPoint** to choose `GPU` or `CPU` individually for the shell (taskbar, Start, flyouts and desktop share one process), File Explorer, Task Manager, Settings, Alles, Disks, Default apps, App Installer and Calendar. Defaults match 1.0.14: the shell, File Explorer and Task Manager use GPU; the other apps and Calendar use CPU. Changes are saved under `winpoint.renderers` in `~/.config/winp-gnome/settings.json` (with explicit `GSK_RENDERER` and `WIN11_*_GL` environment variables still taking precedence) and apply the next time each process starts. Use **Restart** on the same page to restart the shell and open WinPoint apps right away (Calendar must be reopened manually), or **Reset** to restore the defaults.

## 1.0.14

2026-12-28

- **The shell, File Explorer and Task Manager now render on the GPU by default.** On both Ubuntu and Omarchy, the taskbar, Start, flyouts, desktop, File Explorer and Task Manager now leave GTK's renderer to the GPU instead of forcing software Cairo rendering on the CPU. This removes Cairo/Pixman CPU redraw overhead while scrolling and animating. The other apps and Calendar keep Cairo for lower memory use. To switch back to software rendering, set `WIN11_SHELL_GL=0` (shell), `WIN11_APP_GL=0` (apps), or an explicit `GSK_RENDERER=cairo`.
- **Fewer repeated background D-Bus calls.** The background service now reads `org.gnome.SettingsDaemon.Rfkill` once per polling cycle instead of three times across network and Bluetooth checks (and reads `rfkill` fallback radios once instead of twice when `gsd` is absent). It also reuses the brightness probe result instead of calling `Backlight` twice on laptops, and checks an unavailable desktop backlight every 30 seconds instead of every 2.5 seconds.

## 1.0.13

2026-12-25

- **On Omarchy, Start opens at the left edge above a left-aligned taskbar.** As in Windows 11, Start opens above the Start button: centred above a centred taskbar, and at the left edge above a left-aligned one. When you change the alignment, Start follows at once. Before, Hyprland always put Start in the middle.
- **Restart WinPoint no longer leaves the old background service running.** After **Restart WinPoint** in Task Manager, or after the taskbar crashed, WinPoint's old background service kept running next to the new one and checked for updates a second time. It now stops together with the taskbar it belongs to.
- **Task Manager says WinPoint.** Task Manager and the notifications pane still used the old name Win11 Shell in a few places, such as "Win11 Shell is restarting…".

## 1.0.12

2026-12-24

- **Windows 11's keyboard shortcuts work in the WinPoint session.** Win+E opens File Explorer, Win+I Settings, Win+S and Win+R search, Win+A Quick Settings, Win+N notifications and the calendar, Win+X the Quick Link menu and Win+D the desktop. Win+Shift+S captures part of the screen, Win+Tab opens Task View and Ctrl+Shift+Esc Task Manager. Win+1 to Win+9 open the apps on the taskbar in their order, as in Windows: they start the app, switch to it, minimise it, or go to its next window.
- **GNOME's shortcuts on the same keys step aside while WinPoint uses them.** Win+A no longer opens GNOME's app grid, and Win+1 to Win+9 no longer start GNOME's favourites. WinPoint takes these keys from GNOME only while it runs, also ones you set yourself, and gives them back when it stops. **Settings › Keyboard shortcuts** shows them as "In use by …".
- **Typing in Start or search keeps the first letter.** The first letter landed selected in the search box and the next key replaced it, so "te" became "e".
- **Start takes the keyboard again after a search.** After you opened the taskbar's search and closed it with Esc, the next Start took no keys at all, not even Esc, until you clicked inside it.

## 1.0.11

2026-12-24

- **Signing in to WinPoint on Ubuntu 26.04 no longer freezes the desktop.** Sometimes the desktop and the taskbar appeared after signing in, but no click or key worked, not even Ctrl+Alt+F3, and restarting didn't help. GNOME started with its overview, and WinPoint closed that overview before GNOME had finished starting up, so the startup never completed. WinPoint now leaves GNOME's startup alone and closes the overview once it's done, without showing it. Is your WinPoint session frozen now? At the login screen, choose **Ubuntu** with the gear button, open a terminal and run `gsettings set org.gnome.shell start-in-overview false`. Then sign in to WinPoint again and update in **Settings › Update & recovery**.

## 1.0.10

2026-12-23

- **WinPoint Setup opens at once on a fresh Ubuntu.** Before, the installer first had to add a compiler and about 100 development packages before its window appeared, and the terminal that Files opens stayed open. The wizard now runs on the Python and GTK 4 that Ubuntu installs by default, so it opens within a second and installs nothing until you select Install. Then it asks once for permission to add the build packages. In Files, turn on **Executable as Program** in the script's Properties and choose **Run as a Program**.
- **Installing on a fresh Ubuntu no longer fails while adding the build packages.** Ubuntu keeps the package lists of its installation day, so the download of an updated package could fail. Setup now refreshes the package lists first, as Ubuntu's own updater does, without asking for a password.
- **Starting WinPoint Setup twice opens one window.** A second start brings the open wizard to the front instead of starting a second installation.

## 1.0.9

2026-12-23

- **The file picker looks like File Explorer.** The Open, Save and Choose folder window that apps show through WinPoint now has File Explorer’s Acrylic Liquid Glass and shadow on Ubuntu, as it already had on Omarchy. On both it shows your icon theme, font and pointer, so folders, drives and files have the same coloured icons as in File Explorer instead of GNOME’s default ones, and it opens wide enough for all its columns.

## 1.0.8

2026-12-23

- **Omarchy and other Hyprland setups stay idle when nothing happens.** An invisible strip that keeps room for the taskbar made Hyprland do work about 60 times a second, so it used several processor cores even at rest. Now Hyprland uses no noticeable processor time at rest.
- **You can drop files on the desktop of a second screen.** As in Windows, files you drag from File Explorer onto the desktop of another screen are moved or copied to your Desktop folder by the same rules, and appear among your desktop icons.
- **Choose your main display and arrange your screens on Omarchy and other Hyprland setups.** In Settings › Display, "Make this my main display" moves the taskbar and the desktop icons to that screen, as in Windows. You can drag the screens to match how they stand on your desk, and each screen keeps its own resolution.
- **Dropped files land where you let go on Omarchy and other Hyprland setups.** Files dropped on the desktop used to land in the middle of the screen.
- **Taskbar buttons reach the bottom edge of the screen.** As in Windows, a click on the very bottom row of the screen reaches the taskbar button above it, so you can move the pointer all the way down and click. With the taskbar aligned left, the bottom-left corner opens Start.
- **The Recycle Bin names files dropped from other windows.** When you drop a file from File Explorer onto the Recycle Bin, the message now shows its name instead of empty quotes.

## 1.0.7

2026-12-23

- **GNOME asks for administrator rights as Windows does.** When an app or an update needs administrator rights in GNOME, the screen dims and WinPoint asks whether the app may make changes to your device, with Yes and No as in Windows. This is the same prompt as on Omarchy and other Hyprland setups. GNOME still checks your password itself. If you turn WinPoint off, GNOME's own password prompt is back.
- **"Show more details" is readable in dark mode on Omarchy and other Hyprland setups.** In the password prompt, the link was almost black on the dark background. It now has the accent colour.

## 1.0.6

2026-12-22

- **Updating from WinPoint 1.0.4 or earlier on Omarchy works.** Since 1.0.5 the update installs WebKitGTK for the Web tab in Start, which needs your password. Before 1.0.5 the WinPoint session on Omarchy and other Hyprland setups has no password prompt, so the update stopped with a message about your internet connection. When there is no password prompt, the update now opens a terminal where you type your password once. If you close it, WinPoint shows the command to run yourself.

## 1.0.5

2026-12-22

- **Start searches your files with Alles and shows web results.** In Start, All and Files now search the index of Alles, newest first, so typing "pdf" puts your latest PDF on top. The Web tab shows DuckDuckGo's results right in Start, as in Windows, and a result opens in your default browser. Nothing goes online until you open the Web tab, and you can turn it off in Privacy & security > Search permissions.
- **Notifications work on Omarchy and other Hyprland setups.** Notifications from apps now appear as pop-ups and in the notification centre, as in Windows. Before, the WinPoint session stopped Omarchy's own notification service without taking over, so these notifications were lost.
- **The desktop folder exists on Omarchy and other Hyprland setups.** Some setups have no Desktop folder, so files dropped on the desktop could not be saved. WinPoint now creates it when it is missing. Files that other apps save there appear on the desktop straight away, without pressing F5.
- **The desktop asks before it replaces a file.** When you drop or paste files on the desktop and one with the same name is already there, the desktop now asks whether to replace it, skip it or keep both, as in Windows. With more than one file you can apply your answer to all of them. Before, the desktop silently kept both.
- **Taskbar settings no longer mention the Ubuntu Dock on Hyprland.** The note about the Ubuntu Dock only applies to Ubuntu, so it is now hidden on Omarchy and other Hyprland setups.
- **WinPoint asks for your password on Omarchy and other Hyprland setups.** When an app or an update needs administrator rights, the screen dims and WinPoint asks whether the app may make changes to your device, as User Account Control does in Windows. Before, such requests failed, because the WinPoint session stops Omarchy's own password prompt.
- **This update asks once for your password.** The Web tab needs WebKitGTK, so the update installs it: a few small packages on Ubuntu, about 38 MB on Omarchy. If WinPoint asks you to update Omarchy first, run the Omarchy system update and then update WinPoint again.

## 1.0.4

2026-12-22

- **Ctrl and Shift work when you drag from File Explorer on Hyprland.** On Omarchy and other Hyprland setups, hold Ctrl while you drag files from File Explorer to the desktop to copy them, or Shift to move them, as in Windows. Hyprland does not pass these keys to the desktop, so File Explorer now tells the desktop which keys were held when you dropped the files. Drags from other apps still follow the standard rules.

## 1.0.3

2026-12-22

- **Desktop drops from another drive are copied on Hyprland too.** On Omarchy and other Hyprland setups, files dragged to the desktop from another drive or another app were moved instead of copied. They are now copied, as in Windows, and files from the same drive are still moved. Holding Ctrl or Shift during the drag changes this on Ubuntu only, because Hyprland does not pass those keys to the desktop.

## 1.0.2

2026-12-22

- **Drag files from File Explorer to the desktop.** Drop files and folders on an empty spot, on a folder on the desktop or on the Recycle Bin. As in Windows, items move when they stay on the same drive and are copied to another drive or from another app. Hold Ctrl to copy or Shift to move. Dropped items appear where you release them and stay selected, and Ctrl+Z on the desktop undoes the drop.
- **Menus stay readable over notifications.** A menu that opens over a notification, such as the taskbar menu near the clock, no longer shows the notification’s text through its glass.
- **Quick Settings opens with steady glass.** The background blur is at full strength from the first frame while Quick Settings slides in. Only the panel itself fades in.

## 1.0.1

2026-12-22

- **The last personal settings move to the new names.** Setup and the updater now also carry over whether the calendar flyout is collapsed, and your own systemd overrides for WinPoint services, such as a CPU priority. Updating from 1.0.0 repairs an installation that was already migrated. Settings that already exist under the new `winp-` names are kept.
- **Every older updater opens the graphical setup.** WinPoint 0.9.0 through 0.9.50 offer 1.0.1 in **Settings › Update & recovery**. **Download and install** opens the verified graphical setup, which pauses the taskbar and builds the release on your computer. This also works if your updater previously asked you to install 1.0.0 manually.

## 1.0.0

2026-12-22

- **Open installers straight from File Explorer.** Double-click a recognised shell script, including WinPoint Setup, and choose Run or open it in your text editor. AppImages can be run once or opened in App Installer. WinPoint asks before making an AppImage executable and rechecks the file before starting it.
- **Installation packages go to App Installer.** DEB, Flatpak, Flatpak reference and Snap files open in the built-in review window. Inspect the package and approve installation there. The system’s file associations can also offer WinPoint App Installer.
- **Upgrade directly from 0.9.50.** The new graphical installer can temporarily pause an existing WinPoint desktop after you close its apps and confirm. If you cancel or setup fails before the migration completes, it restores the prior taskbar. Settings and calendar events move to the `winp-gnome` and `winp-gnome-calendar` folders. Sign out and back in after installation.
- **One locally built release for x86-64 and ARM64.** The same installer and source archive serve Ubuntu and Omarchy. WinPoint and Acrylic are built on your computer, and future updates reuse the Cargo build cache. No precompiled WinPoint programs or plugins are distributed.

## 0.9.51

2026-12-22

- **One source release for x86-64 and ARM64.** Ubuntu and Omarchy share a graphical setup script and a source archive. Your computer builds the wizard and WinPoint locally. On Omarchy it also builds Acrylic for the installed Hyprland version.
- **Faster repeat builds.** Setup and the built-in updater verify the source download and reuse the local Cargo cache. The first build takes longer. You can cancel an update during preparation.
- **New program and data names.** WinPoint programs now use the `winp-` prefix. Setup moves settings and calendar events to `winp-gnome` and `winp-gnome-calendar`. It stops if both old and new folders exist so you can check your files. Existing calendar links still open.

## 0.9.50

2026-12-22

- **Steadier Acrylic glass.** Native app windows keep their blur strength throughout the focus transition while the glass tint fades in and out. The blur is 25% stronger and dark glass backgrounds and tints are 30% darker. The liquid edge refraction, highlights and subtle grain remain visible.
- **Cleaner glass over fine text while moving a window.** GNOME filters the background snapshots before downsampling. Hyprland refreshes enough of the scene to cover the full blur and refraction kernel. In the GNOME one-pixel drag test, background luminance variation fell by more than 99%.
- **Correct rounded glass corners.** The glass follows the shape of the window, Start menu and context menus, including square maximized and tiled windows. GTK menu surfaces and compositor masks are aligned.
- The 17 GNOME visual checks and 29 existing glass, move, resize and memory checks passed. Native x86-64 and ARM64 Hyprland builds and live focus, movement, theme and corner checks passed on the matching compositor. The extended ARM64 Start-over-text test was limited by the emulated background client lifetime; this visual check passed on x86-64.
- Sign out and back in after installing the update to load the new GNOME extension or Hyprland plugin. When the optional Hyprland plugin is unavailable, the ordinary compositor blur remains available.

## 0.9.49

2026-12-21

- **Clearer installation and removal on Omarchy.** Omarchy no longer shows Ubuntu-only system upgrade instructions at the end of installation. When removing WinPoint, the uninstaller checks the compositor's response and reports when the desktop needs a fresh sign-in to finish restoring it. The message about restarting Omarchy's desktop components also applies to the current Quickshell-based desktop.
- **Installation and removal guidance.** The English and Dutch README instructions now cover both Ubuntu and Omarchy. The same native x86-64 and ARM64 downloads, automatic package selection and Acrylic fallback are available.
- Installation, removal and reinstall checks passed on Ubuntu 26.04 and 26.10, and Omarchy 4.6.1 on x86-64 and ARM64. Personal files, settings and Calendar data are preserved.

## 0.9.48

2026-12-21

- **Native ARM64 and x86-64 packages in one release.** WinPoint supports Ubuntu and Omarchy on both architectures. Each download contains all 19 native executables. The shared terminal installer selects the correct package automatically, and the graphical installers and in-app updater use the architecture of the system.
- **Omarchy 4.6.1 on ARM64.** Verified from the original ISO with no system package changes, and after applying the available stable updates. Matching native Acrylic plugins and local recovery support the compositor's exact build. Safe mode keeps the desktop usable if Acrylic cannot load.
- **Start fits shorter displays.** The Start menu adapts to the available logical monitor height, including 720p and scaled displays, with the original layout on larger displays.

## 0.9.47

2026-12-21

- **Title bar preferences for Ubuntu and Omarchy.** Find Title bars under Apps in Settings, search installed applications, and choose Automatic, Always show or Never show for each app. The same choice is available in the app's advanced settings, and existing preferences are preserved.
- **Automatic window controls on Hyprland.** Use window decoration negotiations and exact application identities to add WinPoint's title bar where a window requests compositor decorations. The default Omarchy app rules also take existing header bars, Chromium's selected frame mode, Remote Omarchy and overlays into account. A window that supplies its own controls keeps them in Automatic mode.
- **Snap windows on Omarchy.** Drag a window to the left or right edge for a half-screen layout, or to the top edge to maximize it. The preview follows the WinPoint accent colour and the monitor's available work area.
- **Reachable window title bars on Ubuntu and Omarchy.** Newly opened oversized floating windows fit the available monitor space where their minimum size permits it. The window's top and caption controls remain reachable even when its minimum size exceeds the work area.
- **Choose your desktop at sign-in on Omarchy.** Open WinPoint startup from the app menu or use Settings › Apps › Startup to turn automatic startup on or off. The change takes effect at the next sign-in, leaving the current desktop running.
- **Automatic Acrylic recovery on Omarchy.** Check the running Hyprland executable before loading the plugin. After a mismatch, a rejected load or an interrupted startup, keep standard blur and try one background rebuild. WinPoint reports the outcome and tries a rebuilt plugin at the next sign-in. You can wait for a compatible update if the build fails. The launcher also supports `--acrylic-status`, `--safe-mode` and `--retry-acrylic`.
- **Use the available taskbar space on Ubuntu and Omarchy.** App buttons fill the space beside the system tray before the overflow menu appears. Centered groups remain centered when space permits, and use the free space on the left as they grow.
- The title bar policy, window geometry, snap zones, launch focus and auto-hide regression checks passed. Includes verified Acrylic plugin builds for Omarchy 4.6.1 (Hyprland 0.57.2-12.1), Omarchy Edge (Hyprland 0.57.2-25) and Arch Hyprland 0.57.2-5, plus all 19 programs. Isolated Stable and Edge compositor tests confirmed plugin loading, title bars, focus-dependent blur and unloading. Sign out and back in after updating so the new compositor integration is loaded.

## 0.9.46

2026-12-21

- **Official Omarchy 4.6.1 support.** Include verified x86-64 Acrylic plugins for the official Omarchy Hyprland 0.57.2-12.1 build and Arch Hyprland 0.57.2-5. The installer selects the exact installed compositor executable and falls back to local compilation for other compatible SDKs, offering to install missing Arch build dependencies when possible.
- **Complete updates with a fresh Hyprland session.** WinPoint asks users to sign out and back in after an update, so the compositor loads the new Acrylic plugin. The bridge releases its service when the compositor exits and the shell replaces stale bridge processes safely. The launcher can start normally even if an old bridge is still present.
- **Verified click focus and Acrylic glass on the official Omarchy ISO.** On Omarchy 4.6.1, the loaded 0.9.45 plugin passed six alternating content and title-bar clicks, and six hover checks. Screenshots and bridge events confirm that blur follows focus and fades away from the previous window.
- The update lifecycle, plugin selection and bridge recovery regressions passed. The release includes the full set of nineteen programs.

## 0.9.45

2026-12-21

- **Keep click-to-focus enabled after Omarchy reloads its configuration.** WinPoint restores and verifies its focus settings when its Hyprland bridge connects or receives a configuration reload event. Hover no longer re-enables window blur due to Omarchy's default focus settings.
- **Activate the clicked window anywhere in its frame or content.** The Acrylic plugin explicitly runs Hyprland's refocus operation on normal pointer clicks, including when a previously focused window has lost actual keyboard focus. Native WinPoint apps also request activation on a click if the optional plugin is unavailable.
- **Bundle a prebuilt Acrylic plugin for Arch x86-64 Hyprland 0.57.2-5.** The installer verifies the plugin and the exact installed Hyprland executable before using it. For other Hyprland builds it tries to build the plugin locally, requesting permission to install missing Arch build packages when their installation does not require changing existing packages.
- The click-focus settings were confirmed to stop hover blur in Omarchy. The Rust host and native app checks, Hyprland 0.57.2 plugin syntax check and isolated installer and focus-configuration tests passed. The full interactive click-selection test is pending.
- **Omarchy 4.6.1 (Hyprland 0.57+).** This is the targeted Omarchy version. Sign out and back in after installing the update to load the native plugin and session configuration. The optional plugin build uses the libeis development headers supplied with Arch's libei package.

## 0.9.44

2026-12-21

- **Keep the selected window's glass active on Omarchy / Hyprland.** Keyboard focus follows clicks and keyboard navigation, including across displays and when floating and tiled windows coexist. Moving the pointer over another window or the desktop keeps the selected window active.
- **Complete the Acrylic focus animation on a stationary screen.** The compositor requests another frame while the blur is transitioning, so no mouse movement is needed to finish the fade.
- **Preserve desktop keyboard controls.** The desktop takes keyboard focus after a deliberate click or an inline rename request. Moving onto the wallpaper does not take focus from an app.
- The Rust shell, Hyprland 0.57.2 plugin and both configuration paths passed code checks. The full Omarchy desktop test is pending. Sign out and back in after installing the update to load the new session configuration and plugin.

## 0.9.43

2026-12-21

- **Keep File Explorer glass during window moves.** GNOME keeps the existing backdrop attached to the window throughout an interactive move, including focus changes during a grab. The glass fades out when the window loses focus and returns when it is activated.
- **Improve Acrylic Liquid Glass on Omarchy / Hyprland 0.57+.** Focus transitions animate between the clear and blurred background, the moving window retains glass, and layer popovers request compositor blur. Calendar uses the shared glass styling and retains its own title bar and caption buttons.
- **Default title bars on Hyprland.** Normal external application windows get a WinPoint title bar by default, with per-app exclusions in Settings. WinPoint's own apps retain their built-in controls. Existing Omarchy decorations remain available if the acrylic plugin cannot load.
- **Install and update the optional Hyprland plugin.** The installer builds it against the target machine's Hyprland headers when the C++23 compiler, CMake and development dependencies are available. It updates the managed GTK blur selectors on existing installs and keeps unrelated stylesheet content.
- GNOME 51 Explorer move/focus regression and Hyprland bridge, installer and shader checks passed. The full Omarchy desktop still needs an interactive check. On Ubuntu and Omarchy, sign out and back in after installing the update to load the new extension or plugin.

## 0.9.42

2026-12-21

- **Fix Task View and taskbar hover preview jumping/misalignment on GNOME and Hyprland, and add major Omarchy / Hyprland 0.57+ (Lua) desktop support.**
  - Fixed live window preview jumping and oversized clones in Task View (`native/shell/src/flyouts/menus/taskview.rs`)
    and taskbar hover previews (`native/shell/src/panel/taskbar/apps.rs`): fallback `gtk::Picture` thumbnails now live
    inside an unmeasured `gtk::Overlay` over a fixed spacer (`thumb_w x thumb_h` / `196 x 110`) so their natural size
    (and height-for-width on portrait windows) never inflates cards before `Clutter.Clone` hides the fallback.
  - Added `max_width_chars(1)` to Task View card titles so long titles no longer widen every card in the homogeneous
    grid, reserved the bottom virtual-desktop strip's exact `150 px` height, ran `render_desktops()` before `render()`,
    and updated thumbnails in place (`update_thumbnails()`) without `flow.remove_all()`.
  - Added the native WinPoint Hyprland 0.57+ plugin source in `host/data/hyprland/acrylic-plugin/`:
    - Exact Acrylic Liquid Glass finish pass (`main.cpp`) mirroring `extension/frostedBridge.js` (bevel refraction,
      9-tap smoothing, saturation, rim light, grain), plus Start entrance/exit motion matching Ubuntu/GNOME and a
      duplicate-load guard.
    - Native `32 px` per-app titlebars (`titlebar.hpp`) for `windows.forceTitlebar` with drag, hover highlights,
      maximize/restore, close, floating open clamp (`y >= 32`), and Hyprland 0.57 Lua minimize dispatch
      (`hl.dsp.window.tag` + `hl.dsp.window.move`).
    - Live compositor window previews (`clones.hpp`) rendering real Wayland surfaces and video subsurfaces in
      `RENDER_LAST_MOMENT` via `CTexPassElement`, including minimized (`special:minimized`) and off-workspace windows.
  - Updated the Hyprland bridge (`host/src/hypr/bridge.rs`, `host/src/hypr/dispatch.rs`, `host/src/hypr/ipc.rs`):
    Lua dispatch helpers, `windows.clones` slot sync with `clones-ready` detection, monotonic `seq` on the `grim`
    thumbnail fallback, and `startMotion` / `startCloseImmediate` flags for exact Start animation and immediate close.
  - Added instant dismissal for Start, Quick Settings, and Notifications (`start-close`, `panel-dismiss-flyout`, direct
    native clicks on taskbar/desktop, and `on_app_window` + window/workspace event guards in `host/data/hyprland/omarchy.lua`
    so desktop right-click menus stay open).
  - Fixed Quick Settings Night Light fallback (`hyprsunset`) under Hyprland (`native/shell/src/flyouts/quick.rs`),
    added immediate blur (`animation: none`) and taskbar right-click popover blur in `HYPR_GLASS_CSS`
    (`scripts/install.py`), and updated Hyprland session switching (`host/data/hyprland/session.lua`), `gtk4-layer-shell`
    scoping (`host/src/lib.rs`, `native/shell/src/wayland.rs`), display/update integration (`host/src/services/display.rs`,
    `native/apps/settings/src/pages/update.rs`, `update_advanced.rs`), Hyprland caption routing (`native/hypr_caption.rs`,
    `native/kit/src/frame.rs`, `native/calendar/src/ui/mod.rs`), updater session checks (`host/src/services/winpoint/`),
    and uninstall cleanup (`scripts/uninstall.py`).
  - Notes: No GNOME extension JavaScript changed in 0.9.42 (only `version-name` in `extension/metadata.json`). On
    Ubuntu, restart WinPoint after updating. On Omarchy / Hyprland 0.57+, `winpoint-acrylic.so` is built from
    `host/data/hyprland/acrylic-plugin/` via CMake and loaded on login.

## 0.9.41

2026-12-19

- **Fix overlay title bar (`windows.forceTitlebar`) dragging, window buttons, resizing, pseudo-maximize, and animation tracking on GNOME 51 / Mutter 51.**
  - Fixed the three caption buttons (minimize, maximize/restore, close) ignoring clicks on GNOME 51: `St.Button` uses
    `Clutter.ClickGesture` and bubbles `button-press-event` to the parent bar, so `bar.connect('button-press-event')`
    now skips the button strip by coordinates and descendant check (`isButtonSource`) instead of intercepting clicks
    and starting a drag or double-click toggle.
  - Replaced `begin_grab_op(Meta.GrabOp.MOVING)` and `global.stage.grab()` with a safe `8 ms` (`120 Hz`)
    `global.get_pointer()` drag loop using `window.move_frame(true, ...)`: the cursor stays locked to the exact spot
    you grab with zero upward jump, tracks fast mouse movement across Wayland windows without crashing GNOME Shell,
    allows dragging partially off-screen, and supports edge snapping (`both`, `left`, `right`) on release.
  - Added pseudo-maximize and vertical snap support (`pseudoMaxRect`, `restoreRectFor`, `pullRestoreRect`,
    `pseudoMaxRoundedMatch`) so maximized and half-screen snapped windows sit at `y = workArea.y + barHeight` with
    `height = workArea.height - barHeight` instead of overlapping client content. Unmaximizes before checking
    `allows_move()` / `allows_resize()`, retries async Wayland resizes after `80 ms`, guards against `priv->is_ready`
    on unmapped actors, never overwrites `lastNormalRect` with a near-full-screen rect, restores to `lastNormalRect`
    (or centered `65% x 70%`) proportionally under the cursor when dragging away from maximized state, and clamps the
    bottom edge inside the work area.
  - Added edge and top-corner resize support (`resizeHitTest` with `nw`, `ne`, `n`, `w`, `e` and resize cursors)
    while leaving `min` and `max` buttons fully clickable.
  - Made the overlay title bar animate alongside window transitions (`animatedBarGeometry` with a `16 ms` follow loop
    matching actor position, width, and opacity) instead of hiding during `size-change`, `minimize`, `unminimize`,
    and `map`, and removed the brittle post-drag position check so the bar never disappears after dragging.
  - Deduplicated bubbled double-clicks (`get_time_us()`), added `clip_to_allocation: true` plus `min-width: 0` in
    `extension/stylesheet.css` so narrow windows and long titles do not overflow the caption buttons, and switched
    automatic clamps to `user_op = false`.
  - Sign out and back in after installing to load the updated GNOME extension.
  - Verified live by the user on GNOME 51 / Wayland (`HDMI-1` at `1.5x` scaling), plus `node --input-type=module --check`,
    unit checks on all 11 exported helpers, `check_pairs.py --warnings` (0 errors, 0 warnings), and `scripts/build.sh`.

## 0.9.40

2026-12-19

- **Fix the opt-in overlay title bar (`windows.forceTitlebar`) on GNOME 51 / Mutter 51 and eliminate wallpaper bleed-through.**
  - Replaced the removed `vertical: false` property on `St.BoxLayout` with `orientation: Clutter.Orientation.HORIZONTAL`
    in `extension/titlebarBridge.js` (fixing `Error: No property vertical on StBoxLayout` on GNOME 51).
  - Replaced the removed `event.get_click_count()` call on Mutter 51 with manual double-click tracking (`400 ms`, `6 px`)
    so clicking, dragging, and double-click maximize/restore work cleanly.
  - Made `.win11-titlebar` fully opaque in `extension/stylesheet.css` (`#202024` dark, `#f3f3f3` light instead of `0.96`
    alpha), matched its top corner radius to WinPoint's `2 px` window frame (`border-radius: 2px 2px 0 0`, close hover
    `border-top-right-radius: 1px`), and extended `titlebarGeometry` by `1 px` downward on non-maximized windows to
    close the bright bottom seam.
  - Stopped the overlay title bar from flipping into `flat` mode and covering the top of non-maximized windows when
    dragged near the top edge: `titlebarGeometry` now keeps the bar above non-maximized windows (only using `flat`
    when maximized or vertically maximized), and `grab-op-begin` / `grab-op-end` tracking clamps non-maximized windows
    below `workArea.y + barHeight` on release via `move_frame` (or `move_resize_frame` when the client is taller than
    `workArea.height - barHeight`).
  - Sign out and back in after installing to load the updated GNOME extension.
  - Verified with `node --input-type=module --check`, Mutter 51 typelib checks, `check_pairs.py --warnings` (0 errors,
    0 warnings), and `scripts/build.sh`.

## 0.9.39

2026-12-19

- **Extract AppImage metadata and icons safely via the sandboxed metadata worker (`unsquashfs`).**
  - Expanded `host/src/services/software/appimage.rs` to locate the embedded squashfs offset (`ELF` + `AI\x02`,
    including extended section counts), parse `.desktop` metadata (`Name`, `Comment`, `X-AppImage-Version`,
    sanitized `Categories`, `Terminal`, `StartupWMClass`), and extract/validate an icon (`.DirIcon`, hicolor, or
    root PNG/SVG; PNG capped at `2048 px` / `2 MiB`, SVG checked via `roxmltree` rejecting `DOCTYPE`, `ENTITY`,
    `script`, `foreignObject`, `on*`, and external `href`/`url()`).
  - Updated `host/src/services/software/worker.rs` (`--inspect appimage`, `--extract-appimage-icon`),
    `inspect.rs`, `software.rs` (preserving metadata names via `_hasMetaName`), and `software/README.md`.
  - Managed AppImage manifests now track optional `icon.png`/`icon.svg` files with strict `validate()` and
    `remove()` checks (`O_NOFOLLOW`, `uid == geteuid()`, `nlink == 1`), leaving unexpected files and the original
    download untouched.
  - Verified with `cargo test -j 1 -p win11-host --lib services::software` (5/5 passed) and `scripts/build.sh`.
- **Add opt-in WinPoint overlay title bar (`windows.forceTitlebar`) for undecorated Wayland apps.**
  - Added `extension/titlebarBridge.js` (`TitlebarOverlay`) and wired it in `extension/extension.js` and
    `extension/stylesheet.css` to render a draggable, focus-aware 32 px WinPoint title bar (icon, title, minimize,
    maximize/restore, close) above apps listed in `settings.windows.forceTitlebar`.
  - Added a `Window` section with an **Always show title bar** (`Titelbalk altijd tonen`) toggle in Settings
    (`native/apps/settings/src/pages/app_advanced.rs`).
  - Sign out and back in after installing to load the updated GNOME extension.
  - Verified with `node --input-type=module --check` and `cargo test -j 1 -p win11-gtk-settings` (195/195 passed).

## 0.9.38

2026-12-19

- **Fix blurred 2 px square corners poking out behind rounded 8 px shell menus (`context`, `jumplist`, `winx`, `tray`).**
  - Added `ROUND_FLYOUTS = new Set(['context', 'jumplist', 'winx', 'tray'])` in `extension/frostedBridge.js` so
    those overlay flyouts clip their compositor blur and outer `border-radius` at `8 px` (matching `--radius-overlay`
    in `native/shell/css/menus.css`) instead of falling through to the `2 px` radius used for app windows and
    `quick`/`notifications`/`toasts` cards.
  - Sign out and back in after installing to load the updated GNOME extension.
  - Verified with `node --input-type=module --check` and `scripts/build.sh`.

## 0.9.37

2026-12-19

- **Add a local "Restart WinPoint" recovery button to Task Manager that works even after a `win11-shell` crash.**
  - Added `Restart WinPoint` (`WinPoint herstarten`) in Task Manager's navigation footer above `Settings`
    (`native/apps/taskmgr/src/main.rs`), visible on every page (and in compact mode with tooltip) without changing the
    active page selection.
  - Added `actions::restart_winpoint` in `native/apps/taskmgr/src/actions.rs` to stop any running or hung
    `win11-shell` (`SIGTERM`, waiting up to 2 s before `SIGKILL`) and relaunch `io.github.win11shell.Panel` via
    `gtk-launch` (falling back to spawning the sibling `win11-panel` binary detached with `setsid()`), independent
    of the shell's HTTP backend.
  - Wired `HostBanner`'s `"Restart Win11 Shell"` recovery button (`native/apps/taskmgr/src/hostbanner.rs`) to
    `actions::restart_winpoint` so the banner recovers a crashed shell instead of calling an unreachable backend.
  - Verified with `cargo test -j 1 -p win11-gtk-taskmgr` (1/1 passed) and `scripts/build.sh`.

## 0.9.36

2026-12-19

- **Add frosted Acrylic blur to all in-window Start menus (account popup, power menu, and right-click context menus).**
  - Added `MenuBackdrop` in `native/shell/src/start/menu.rs` (matching `win11-kit`'s `FrostedBackdrop` approach used
    in Explorer): captures the underlying Start panel (`overlay.child()`) right before opening any Start menu, renders
    a cached Gaussian-blurred crop (`BLUR_RADIUS = 36`, `8 px` rounded corners) behind the menu items, and automatically
    invalidates the cached crop when the menu moves or grows (for example when `Uninstall` is appended asynchronously).
  - Updated `native/shell/css/start.css` so `.w11-smenu-backdrop` (`rgba(24, 26, 32, 0.78)` dark / `rgba(246, 247, 250, 0.82)`
    light) and `.w11-smenu-items` (`--frosted-tint`, radial glint/bloom, and inset highlights) sit flush without a
    double border in transparent mode while preserving the solid `--st-menu` fallback in opaque and high-contrast modes.
  - Verified with `cargo test -j 1 -p win11-shell` (55/55 passed, including 2 new Start menu CSS and blur tests) and
    `cargo build --release -j 1 -p win11-shell`.

## 0.9.35

2026-12-18

- **Fix `Desktop Icons 1` (`com.rastersoft.ding`) repeatedly popping in and out of the taskbar on Ubuntu.**
  - Exported `isDingDesktopWindow(window)` in `extension/desktopBridge.js` to match only DING desktop surfaces
    (`Meta.WindowType.DESKTOP` or title starting with `Desktop Icons `), never normal DING settings/file windows.
  - Stopped calling `window.inhibit_mapped()` before DING finishes mapping a new desktop window: Ubuntu's
    `ding@rastersoft.com` (GNOME 50/51) cancels its 6-second launch watchdog and sets `Meta.WindowType.DESKTOP`
    only inside `global.window_manager`'s `map` signal (`emulateX11WindowType.js`). Blocking `map` caused DING to
    call `force_exit()` and relaunch in a loop.
  - Hid new DING desktop windows quietly while mapping (`hide_from_window_list()`, `skipNextEffect`, `opacity = 0`),
    then inhibited, lowered, hid the actor, and restored opacity once `Meta.WindowType.DESKTOP` is set. Replaced
    `_inhibitedDing` with `_hiddenDing` (`Map`) so disabling or locking cleanly restores `uninhibit_mapped()`,
    actor visibility, opacity, and `show_in_window_list()`.
  - Filtered `!isDingDesktopWindow(window)` inside `_userWindows()` in `extension/panelBridge.js`, keeping DING out
    of the taskbar, previews, live clones, Task View, and Alt+Tab.
  - Sign out and back in after installing to load the updated GNOME extension.
  Verified with `check_pairs.py --warnings` (0 errors, 0 warnings), `node --input-type=module --check`, a mocked
  `NativeDesktopBridge` unit check, and the headless GNOME 51 `frosted-glass.py` regression (29/29 checks).

## 0.9.34

2026-12-18

- **Fix duplicate stacked taskbars and monitor placement on multi-monitor Hyprland / Omarchy setups.**
  - Fixed `host/src/hypr/bridge.rs` so `logical_x()` and `logical_y()` no longer divide Hyprland's already-logical
    `j/monitors` `x`/`y` coordinates by `scale`, accounted for 90°/270° `transform` rotation in logical `w`/`h`,
    switched `desktop.geometry` `areas` to logical dimensions, included each monitor's Wayland connector `name` in
    `panel.geometry`, `panel.monitors`, and `desktop.geometry`, and added `taskbar-secondary` blur entries to
    `backdrop_windows`.
  - Added connector-first monitor resolution (`wayland::monitor_by_name`, `resolve_monitor`, `monitor_connector`) in
    `native/shell/src/wayland.rs` and wired it into `panel/mod.rs`, `panel/strips.rs`, `desktop/grid.rs`,
    `desktop/screens.rs`, and `desktop/mod.rs` instead of hardcoded `monitor_at(0, 0)` or `display.monitors().item(id)`.
    Added a hard guard in `panel/strips.rs` preventing a secondary strip from ever attaching to the primary panel's
    monitor connector.
  - Added missing `layerrule` for `win11-panel-strip` and fallback `windowrule` patterns for
    `SecondaryTaskbar.Monitor*` and `SecondaryDesktop.Monitor*` in `host/data/hyprland/winpoint.conf`.
  - Fixed Start menu focus/click loss on Hyprland: `nativeBackdrop.start` now reads `phase == "open"` (matching
    `Start::glass_phase` instead of expecting an absent `open` boolean), clears `start_open` when another window takes
    focus, and binds Start to the primary monitor connector instead of `None`.
  - Fixed restoring minimized windows on Hyprland (`windows.focus` / `windows.restore` / `windows.minimize` /
    `windows.showDesktop`): always checks `j/clients` for `special:minimized` or `special:desktop` (case-insensitive
    address match), restores via `movetoworkspace` (with `movetoworkspacesilent` + `workspace` fallback), clears
    `minimized_from` / `show_desktop_hidden` after moving, and emits `sync_and_emit()` immediately.
  Verified with `Hyprland 0.56.2 --verify-config` (`config ok`), `host` `hypr` tests (7 passed, 0 failed), and
  `native` `win11-shell` tests (53 passed, 0 failed).

## 0.9.33

2026-12-18

- **Add native Hyprland and Omarchy support alongside GNOME 50/51.**
  - Added a Hyprland IPC client and D-Bus `io.github.win11shell.GnomeBridge` server inside `win11-panel --hypr-bridge`
    (`host/src/hypr/{mod.rs,ipc.rs,bridge.rs}`, `host/src/bin/panel.rs`, `host/src/lib.rs`, reusing IPC helpers in
    `host/src/services/display.rs`). Supports monitor/workspace geometry, `addreserved` struts, window list and actions
    (focus, minimize, maximize, restore, close, pin, snap, show desktop, move to workspace), Start and Task View
    triggers, optional `grim` thumbnails, and `nativeBackdrop.*` blur signaling.
  - Added runtime `dlopen` bindings for `libgtk4-layer-shell.so.0` and automatic `win11-panel --hypr-bridge` startup
    when `HYPRLAND_INSTANCE_SIGNATURE` is set (`native/shell/src/{wayland.rs,main.rs}`), wired into the panel, desktop,
    Start menu, and flyouts with no hard `.so` dependency on Ubuntu/GNOME.
  - Added a Hyprland guard in `host/src/post_upgrade.rs` so the post-upgrade check exits cleanly without waiting for
    GNOME Shell.
  - Added Hyprland 0.50+ and Omarchy integration configs under `host/data/hyprland/` (`winpoint.conf`, `omarchy.conf`,
    `winpoint-hyprland.desktop`) with Acrylic blur rules, `layerrule` and fallback `windowrule` entries, `waybar`/`mako`
    handoff, and Windows 11 shortcuts (`SUPER`, `SUPER+Tab`, `SUPER+D`, `SUPER+E`, `SUPER+I`).
  - Updated `scripts/install.py`, `scripts/uninstall.py`, and `scripts/build.sh` with `--hyprland` / `--omarchy` flags
    and Arch/Omarchy auto-detection when GNOME Shell is absent, `pacman` dependency hints, user-local
    `~/.config/winpoint/{hyprland.conf,omarchy.conf}` and `<prefix>/bin/winpoint-hyprland` installation/removal, and
    no GNOME `pkexec` session step in Hyprland mode. Preserves the 19-binary layout and Ubuntu/GNOME 50/51 behaviour.
  - Added live toggle controls to `<prefix>/bin/winpoint-hyprland` (`--on`, `--off`, `--toggle`, `--status`) so
    Hyprland and Omarchy users can enable or disable WinPoint without uninstalling or signing out (resets monitor
    `addreserved` struts, runs `hyprctl reload`, and restores `waybar`/`mako` on Omarchy when turned off).
  - Upgraded `scripts/uninstall.py` for clean live Hyprland/Omarchy removal: allows uninstalling inside
    `Hyprland:WinPoint` (while keeping the GNOME WinPoint guard), stops running `win11-panel`/`win11-shell` processes
    for the prefix, strips WinPoint's own `source = ...` lines from `~/.config/hypr/hyprland.conf`, clears monitor
    `addreserved` struts and runs `hyprctl reload`, restarts `waybar`/`mako` when Omarchy is present, and skips GNOME
    `--gnome-look`/AccountsService/`GSettings` steps when GNOME Shell is absent.
  Verified on headless GNOME 51 (`frosted-glass.py`, 29/29 checks), `Hyprland 0.56.2 --verify-config`, isolated
  `--hyprland` install/uninstall and live Hyprland uninstall smoke checks, `check_pairs.py` (0 errors, 0 warnings), and
  `native` unit tests (288 passed, 0 failed).

## 0.9.32

2026-12-18

- **Restore Acrylic liquid edge refraction, 9-tap smoothing, and rounded backdrop blur on GNOME 50/51.** Fixed two
  compositor shader bugs in `extension/frostedBridge.js` (`ModernRefraction` on `Clutter.ShaderEffect`):
  - Replaced `cogl_modelview_matrix * cogl_position_in` minus `win11_origin` (which produced eye/view coordinates rather
    than actor-local pixels and caused the `win11_corner` SDF mask to discard app and Start backdrops while applying
    taskbar bevel bending across the entire bar) with actor-local `cogl_position_in.xy`.
  - Moved liquid inward bevel light bending (`win11_bevel`, `win11_strength`), 9-tap Acrylic smoothing (`cogl_sampler`,
    screen-to-UV Jacobian derivatives via `dFdx`/`dFdy`), saturation enrichment (`1.28`), fine grain (`0.038`), and
    `8 px` / `2 px` SDF rounded-corner clipping into layer 0 `Cogl.SnippetHook.TEXTURE_LOOKUP` (`MODERN_LOOKUP_SNIPPET`,
    tracking pipeline switches via `this._pipeline !== pipeline` and keeping `MODERN_FRAGMENT_SNIPPET` empty so
    declarations never collide or go missing on NVIDIA/Mutter 51).
  Verified on headless GNOME 51 with zero shader errors across Settings, Start, taskbar, and Explorer View popovers.
  Because the GNOME Shell extension changed, sign out and back in after installing to load it.

## 0.9.31

2026-12-18

- **Fix square corner artifacts on Explorer dropdowns and frosted popups.** Updated `ModernRefraction` in
  `extension/frostedBridge.js` to provide `vfunc_get_static_snippet()` for `Clutter.ShaderEffect` uniform uploads,
  drop `cogl_sampler0` in `MODERN_REFRACTION_GLSL`, and compute actor-local pixel coordinates via
  `cogl_modelview_matrix` minus live per-frame `win11_origin` (with multi-monitor stage-view layout offset). Padded and
  downscaled `Shell.BlurEffect` buffers behind `Sort`, `View`, and context popups now clip pixel-perfectly to their
  `8 px` rounded corners.
- **Add taskbar tray recording and screen-sharing indicator with stop control.** Mirrored GNOME Shell’s
  `Main.screenshotUI.screencast_in_progress` and `global.backend.get_remote_access_controller()` sessions in
  `extension/panelBridge.js` (`panel.recordingStatus`, `panel.stopRecording`, `panel.recordingChanged`) into a native
  taskbar pill (`native/shell/src/panel/taskbar/recording.rs`, `taskbar.css`, `icons.rs`) displaying a pulsing red dot,
  elapsed `m:ss` timer (or sharing label), and stop icon so active screen recordings stay visible in the tray and stop on
  click or via right-click menu. Guarded `Main.screenshotUI` signal disconnect on `destroy` to avoid shutdown warnings.
- **Double Acrylic blur strength and animate window focus blur fades.** Doubled the global `Shell.BlurEffect` blur
  `radius` from `16` to `32` in `extension/panelBridge.js` and `extension/frostedBridge.js` across all windows, Start,
  taskbar, flyouts, and popups for deeper Acrylic glass, and synchronized a `340 ms` `Clutter.Timeline` blur-radius
  tween (`FOCUS_FADE_MS = 340`, `FOCUS_BLUR_HOLD_MS = 380`) with `340 ms` GTK CSS frame, layer, and Explorer toolbar
  transitions (`native/kit/css/frame.css`, `native/apps/explorer/css/explorer.css`,
  `native/calendar/css/calendar.css`), all disabled under `w11-reduce-motion`. Because the GNOME Shell extension
  changed, sign out and back in after installing to load it.

## 0.9.30

2026-12-18

- **Remove 1 px transparent border around windows and frosted popovers.** Eliminated the 1 px unblurred perimeter in
  `extension/frostedBridge.js` (`_place`: `inset = 0` everywhere with rounded corner clipping via `win11_radius` in
  `REFRACTION_GLSL`) so compositor blur sits flush against every window, Start, flyout, and popover edge. Removed the
  1 px border margin on in-app frosted popovers (`native/kit/css/controls.css`, `native/kit/src/controls/frosted.rs`
  `CORNER_RADIUS = 8.0`), application frames (`native/kit/css/frame.css`, `native/calendar/css/calendar.css`), and
  frosted shell surfaces (`native/shell/css/base.css`, `menus.css`, `start.css`, `taskbar.css`, `desktop.css`) so
  frosted glass and content fill edge-to-edge without a 1 px see-through rim or focus-switch size shift.
- **Fix missing backdrop blur on taskbar context menus and popups.** Placed `popup` backdrops explicitly from
  `item.rect` in `extension/frostedBridge.js` instead of binding them with `Clutter.BindConstraint` (which left
  `win11-frosted-popup` unallocated at `(0, 0)` while `w11-tb-menu` rendered unblurred in the bottom-right corner),
  matched `8 px` rounded popup corners with `win11_radius`, and recognized `Meta.WindowType.MENU` popups across
  `frostedBridge.js`, `panelBridge.js`, and `cloneBridge.js`.
- **Dismiss Start, Search, and flyouts when clicking empty taskbar space.** Added an empty-space click handler on the
  main and secondary taskbars (`native/shell/src/panel/taskbar.rs`: `hit_bar_control`, `dismiss_on_empty_click`) so
  left, middle, or right clicks outside `.w11-tb-hit` taskbar controls immediately dismiss open Start menus, Search /
  taskbar search (collapsing the search pill and clearing input focus), and open flyouts instead of leaving them open
  on screen.
- **Smooth window focus blur transitions and Explorer / kit UI animations.** Added a `180 ms` cubic-bezier fade between
  opaque inactive Mica and blurred translucent active glass (`native/kit/css/frame.css`,
  `native/calendar/css/calendar.css`), paired with a `210 ms` focus-loss blur hold (`FOCUS_BLUR_HOLD_MS`) and `110 ms`
  popup entrance fade in `extension/frostedBridge.js` so switching focus smoothly animates blur and translucency
  without snapping to unblurred backgrounds. Animated File Explorer folder transitions (`xp-enter`), new tabs
  (`xp-tab-enter`), sliding Start/This PC collapsible sections (`gtk::Revealer`), details/preview pane entrances
  (`xp-pane-enter`, `xp-details-fade`), photo gallery hover/tap feedback, and snappy hover/press/toast micro-animations
  across `win11-kit` (`controls.css`, `frame.css`), all disabled under `w11-reduce-motion`. Because the GNOME Shell
  extension changed, sign out and back in after installing to load it.

## 0.9.29

2026-12-18

- **Frosted Acrylic blur for in-app menus and dropdowns.** Added `FrostedBackdrop` in `win11-kit` (`controls/frosted.rs`,
  `controls/menu.rs`, `controls/inputs.rs`, `css/controls.css`): right before any in-app menu, nested submenu, `Dropdown`,
  or `SearchBox` popup opens inside an `AppWindow`, it captures the underlying window layer and renders a cached
  Gaussian-blurred slice (`36 px` blur radius, `7 px` inner corner clip) behind `--frosted-tint`, `--frosted-glint`,
  `--frosted-bloom`, `--frosted-rim`, `--frosted-highlight`, and `--frosted-inner-edge`. Matches shell menus (`win11-shell`)
  visually with zero sharp underlying text bleed-through, while keeping solid `--menu-bg` / `--layer-solid` fallbacks when
  transparency is disabled or high contrast (`w11-hc`) is active.

## 0.9.28

2026-12-18

- **Light-mode-equivalent dark mode cards and controls.** Raised dark mode card, button, search box, Quick Settings
  tile, Task Manager chip/card/hover (`--tm-card-hover: rgba(58, 61, 70, 0.82)`), and Notification card fills from
  near-transparent `4-6%` white to crisp lifted dark slate (`--bg-card: rgba(44, 46, 52, 0.74)`, `--fill-control:
  rgba(50, 52, 60, 0.76)`, `--fill-control-2: rgba(62, 65, 74, 0.84)`) across `win11-kit`, `win11-shell`,
  `win11-calendar`, Settings, Task Manager, and Disks, matching Light Mode's crisp elevated contrast over translucent
  blurred windows.
- **Solid in-app dropdown menus, compact centered Explorer buttons, and 4 px / 8 px radii.** Kept in-app popovers,
  dropdowns (`New`, `Sort`, `View`), and dialogs on solid `--menu-bg` / `--layer-solid` / `--bg-dialog-*` fills instead
  of translucent `--frosted-tint` so unblurred app sidebars never bleed behind menus (`controls.css`); centered Explorer
  and Task Manager command-bar button rows at compact widths and `32 px` height with zero wasted right-side icon
  padding (`toolbar.rs`, `explorer.css`, `taskmgr.css`, `util.rs`); and restored `--radius-control: 4px`,
  `--radius-card: 8px`, and `--radius-overlay: 8px` (`tokens.css`, `base.css`).
- **50% softer frosted texture grain aligned with Start.** Reduced `REFRACTION_GLSL` grain amplitude from `0.075` to
  `0.038` and attached the blur/grain shader directly on `entry.backdrop` for Start menu and flyouts in
  `extension/frostedBridge.js`. Sign out and back in after updating so the updated GNOME Shell extension loads.

## 0.9.27

2026-12-18

- **Lighter Acrylic glass with more background color.** Reduced `--frosted-tint` opacity from `0.89` (dark) / `0.91`
  (light) to `0.56` / `0.64`, `--tb-tint` / `--tb-glass` to `0.54` / `0.62`, and `.w11-tv-strip` to `0.54` / `0.66`,
  and boosted blurred backdrop vibrancy (`1.15 -> 1.28` in `extension/frostedBridge.js`) so windows, taskbar, Start,
  Quick Settings, and Notifications look lighter and let much more wallpaper and window color show through.
- **Rounded taskbar search pill and Start menu.** Restored the pill corners (`16 px`) on the taskbar search bar
  (`.w11-tb-searchbox` in `native/shell/css/taskbar.css`) and restored the rounded Start menu geometry (`8 px` on
  `.w11-start`, `.w11-detail`, `.w11-smenu`, `4 px` on Start buttons/pills/rows, and `18 px` / `13 px` on the Start
  search box in `native/shell/css/start.css`).
- **Matching Start menu blur backdrop corners.** Updated `extension/frostedBridge.js` so `item.kind === 'start'`
  uses `8 px` outer rounding and a matching `3 px` corner inset while regular windows and popups keep `2 px`. Sign out
  and back in after updating so the updated GNOME Shell extension loads.

## 0.9.26

2026-12-18

- **Taskbar file drag spring-loading.** Hovering dragged files for ~`350 ms` over a taskbar app button (`w11-tb-app`)
  now brings a running or minimized window straight to the foreground, opens the multi-window preview switcher (with
  `350 ms` hover-to-focus per preview card without grabbing focus away from the active drag), or launches a pinned
  app so you can drop the files directly inside it (`apps.rs`, `taskbar.css`).
- **Full-size Explorer Details video thumbnails.** Requested `2x`-resolution video posters (`480-1024 px`) in the
  Explorer Details pane and stopped dividing `fit_picture()` textures by `2.0` unconditionally or vertically expanding
  `preview_box()`, so video posters and cached `256 px` thumbnails display at crisp `240 x 135` logical size at the
  top of the Details pane (`details.rs`).

## 0.9.25

2026-12-18

- **Smooth Acrylic blur over crisp white text.** Kept `Shell.BlurEffect` at `radius: 16` (`2x` downscale so thin text
  lines never blink or jump during a window drag) and added a 9-tap smoothing filter ring (`±5.5` and `±12.5 px`)
  plus subtle Acrylic grain (`0.085`) directly in `REFRACTION_GLSL` (`extension/frostedBridge.js`, `panelBridge.js`).
  Sign out and back in after updating so the updated GNOME Shell extension loads.
- **Minimal 2 px geometry and neutral ~90% Acrylic glass.** Tightened `--radius-*`, windows, Start menu, Quick
  Settings, notifications, menus, search bar, cards, tooltips, and scrollbars to `2 px` minimal corners across
  `win11-kit`, `win11-shell`, `win11-calendar`, and the compositor backdrop (`1 px` unblurred rim), and tuned dark/light
  glass to calm neutral charcoal (`0.89`) and ice-white (`0.91`) with crisp `1 px` hairline rims and top highlights.
- **Full-height sidebar accent and dock taskbar indicators.** Updated navigation items (`w11-nav-item`) to a full-height
  `3 px` left accent strip on a subtle fill and updated taskbar running/active bars (`w11-tb-ind`) to `2 px` crisp
  bottom indicators spanning the active app button (`taskbar.css`).

## 0.9.24

2026-12-18

- **Deeper Acrylic blur and Windows-style frosted grain.** Increased compositor frosted glass blur radius from `14` to
  `38` (raising the ceiling in `frostedBridge.js` to `64`), added subtle Acrylic luminosity enrichment and fine
  pixel-locked frosted grain in `REFRACTION_GLSL` across all blurred surfaces, and softened dark/light `--frosted-*`
  tints with crisper rust-glass specular highlights. Sign out and back in after updating so the updated GNOME Shell
  extension loads.
- **Rust-glass non-overlay scrollbars with resize clearance.** Disabled GTK overlay scrolling across native apps
  (`win11-kit`) and the native shell (`win11-shell`) so scrollbars always reserve dedicated space beside text, widened
  and restyled the trough and pill slider in rust-glass (`tokens.css` and `base.css`), and added an `8 px` edge
  margin clear of the `5 px` window resize strip.

## 0.9.23

2026-12-18

- **Open straight to the WinPoint desktop at sign-in.** Suppressed GNOME Shell's startup Overview in
  `extension/extension.js` (`_suppressStartupOverview`) during WinPoint session startup without altering the user's
  shared `org.gnome.shell` GSettings for Ubuntu sessions. Sign out and back in after updating so the updated GNOME
  Shell extension loads.
- **Sign-in screen wallpaper and display resolution in Settings.** Added `machine.login.screen.get`,
  `machine.login.screen.setBackground` (`com.ubuntu.login-screen` via dconf and `pkexec`, supporting desktop wallpaper
  copy, custom images including SVG conversion, fit modes, and reset), and `machine.login.screen.setDisplay`
  (`/etc/xdg/monitors.xml` resolution/scale selection, user layout copy, and reset), wired into **Personalisation ›
  Background** and **System › Display**.

## 0.9.22

2026-12-18

- **Show total RAM used in Task Manager's Memory column header.** Replaced the percentage readout above the Processes
  Memory column (`processes.rs`) with the formatted total used RAM value (for example `16.4 GB`), matching the unit scale
  shown in Summary and Performance.

## 0.9.21

2026-12-18

- **Expanded Task Manager telemetry, process inspection, and controls.** Added per-process GPU usage, GPU memory,
  and network bandwidth columns (`nvidia-smi pmon`, DRM `fdinfo`, `ss -tinpOH`); end process tree, suspend/resume,
  nice priority, and CPU affinity controls (`sysmon.endTree`, `sysmon.setPaused`, `sysmon.setPriority`,
  `sysmon.setAffinity`); a 5-tab process Properties inspector (`sysmon.inspect`: Overview, Network, Open files,
  Threads, Environment); system-wide `systemd` services (`pkexec systemctl`) with a `journalctl` log viewer
  (`sysmon.serviceLogs`); battery, CPU power, zRAM/zswap, disk temperature, and S.M.A.R.T. telemetry in Performance
  and Health; and quick filter chips across Processes, Details, and Services.
- **Single animated taskbar search bar.** Removed the duplicate search input inside the Start menu when the taskbar
  search box is active (routing type-to-search and shortcuts directly to the taskbar), and made the taskbar search
  pill start compact and animate smoothly wider when clicked or focused.

## 0.9.20

2026-12-18

- **Hide Hyprland-only user services in Task Manager outside Hyprland sessions.** Skip Hyprland compositor daemons
  (`hypridle.service`, `hyprpolkitagent.service`, `hyprpaper.service`, `hyprsunset.service`, `hyprland-*.service`,
  and `xdg-desktop-portal-hyprland.service`) in `sysmon.services` and `sysmon.health` when the active session is
  not Hyprland, preventing irrelevant failed-service warnings on systems where those packages remain installed.

## 0.9.19

2026-12-18

- **Live `Clutter.Clone` and thumbnail previews for minimized windows.** Keep cloning and snapshotting minimized
  or off-workspace windows in `cloneBridge.js` and `panelBridge.js` (`windows.thumbnails`) as long as their
  compositor actor retains a live surface, so Task View and taskbar hover previews show crisp window content
  instead of falling back to an icon.

## 0.9.18

2026-12-18

- **Live `Clutter.Clone` window thumbnails in Task View and taskbar hover previews.** Added `NativeCloneBridge` (`extension/cloneBridge.js`) and wired `panelBridge.js`, `taskview.rs`, and `apps.rs` so open windows render live scaled previews inside Task View cards and taskbar hover popovers on GNOME 50 and 51.
- **Tray icon drag-and-drop between taskbar and overflow.** Added dragging between taskbar tray icons, the overflow chevron, and overflow grid cells, and gave the flyout dismiss layer a bottom margin matching the taskbar strip so drops from the open tray flyout land cleanly on the taskbar.
- **Keep off-screen window glass aligned and extend multi-monitor support.** Kept the desktop `SceneLayer` unclipped by window span so `rust-glass` stays anchored when dragging past screen edges, handled intersecting multi-monitor desktops, fixed rounded-frame corner clipping, and fixed desktop right-click menu reopening.
- **Universal tray / quick-settings sync, virtual desktop polish, and Fluent animations.** Fixed stuck tray/quick-settings items and missing tray apps (such as Sunshine) generically in `tray.rs`, improved Task View virtual desktop shortcuts and drag-and-drop, aligned Task Manager table columns and resizing, and refreshed all `docs/screenshots/`.

## 0.9.17

2026-12-17

- **Keep blurred background layers locked to the real scene during Start and flyout motion.** Included active
  `translation_x`/`translation_y` in `NativeFrostedBridge._origin()` and updated glass layers every compositor frame
  via `Clutter.Timeline` so the desktop and windows behind Start or Quick Settings stay aligned at 0 px offset while
  animating.
- **Smooth Start open and close motion without clipping.** Move `entry.outer` and the Start window together over
  12 px (`220 ms` `easeOutCubic` on open, `167 ms` drop + fade on close) from the top of the taskbar with full
  opacity on open so rounded corners stay intact and sharp background windows never bleed through the glass.

## 0.9.16

2026-12-17

- **Frosted glass and edge refraction across every WinPoint surface.** Extended GNOME Shell compositor blur and edge
  refraction to the taskbar, Quick Settings, the notification centre, the Win+X menu, pop-up notification toasts
  (`toastGlass`), and app windows (`w11-glass`), keeping backdrop layers aligned during drags and falling back cleanly
  when transparency is off or high contrast is enabled.
- **Smooth Start open and close motion.** Synchronized Start's rise and drop animation in `frostedBridge.js`
  (`startMotion`) so the window and its glass move together on the compositor clock without trailing or unblurred
  frames, and tuned Start sizing so rows fit without scrolling.
- **`rust-glass`-inspired droplet toggle switches.** Updated `w11-switch` (`win11-kit`) and `q-switch` (Quick
  Settings) to a 40×20 Windows track with a glossy 24×16 droplet thumb that lifts into a clear glass lens while
  pressed, bounces subtly after toggling, and supports GNOME On/Off shapes (`show-status-shapes`). Added an optional
  standalone `native/examples/glass-preview` Wayland example built on `rust-glass` 0.4.0.

## 0.9.15

2026-12-15

- **Keep Settings avatars at exact pixel size without extra vertical space.** Used a `gtk::Overlay` with
  `set_measure_overlay(false)` and `set_clip_overlay(true)` in `common::avatar` so 2× HiDPI textures stay sharp inside
  their 60×60 circle without stretching the sidebar user card.
- **Harden DING desktop hiding in the WinPoint session.** Listen to `notify::title`, match `Desktop Icons ` windows,
  lower them, and hide their window actor alongside `inhibit_mapped()` when WinPoint's desktop is active.

## 0.9.14

2026-12-15

- **Support Ubuntu 26.10 (GNOME Shell 51) alongside Ubuntu 26.04 LTS (GNOME Shell 50).** Added `"51"` to
  `extension/metadata.json` (`shell-version`), marked `stonking` (`26.10`) as tested in `host/data/releases.json`,
  and handled Mutter 51's removal of `org.gnome.mutter` `experimental-features` in the GSettings allowlist and
  Settings › Display's legacy app-scaling toggle.
- **Keep Ubuntu 26.04 LTS support intact.** All GNOME 50 / Ubuntu 26.04 compatibility, session files, and runtime
  checks remain in place.

## 0.9.13

2026-12-02

- **Confirm app activation before reporting success.** The app starter waits for GIO's desktop-entry or default-file
  activation to finish, including requests forwarded to an already running app. Activation errors reach the caller;
  an unanswered request is bounded without retrying the launch or terminating the app.
- **Bring explicitly launched windows to the front.** Recognize late and quiet windows by their startup token,
  desktop identity or declared application alias. Wait for a usable window, restore requested existing windows,
  and keep unrelated apps under GNOME's normal focus rules. A newer launch or subsequent user input retires the
  earlier request, so a slow app cannot later take focus from what the user is doing.

## 0.9.12

2026-11-29

- **Drag desktop files into apps.** Drag one or more real files from the desktop into applications that accept
  standard file drops, using the same file-list and URI formats as Explorer. Spaces, Unicode, `#` and `%` in
  filenames are preserved. An external copy or Escape cancellation keeps the source files and saved desktop
  positions unchanged; moving icons within the grid and dropping files into desktop folders still work.
- **Reach icons on a crowded desktop.** Extra icons are available through a scrollable More menu instead of
  disappearing beyond the screen. Mouse and keyboard access keep hidden items from taking invisible focus or
  opening a rename field outside the desktop.
- **Keep freely placed icon positions.** Refreshing the desktop preserves overlapping positions when grid
  alignment is off. Moving or pasting another item keeps existing saved coordinates, including positions that
  a smaller screen temporarily relocates.
- **Scale desktop and Start captions with the text size.** Desktop labels now follow GNOME's text scaling.
  Start's pinned captions wrap to two lines with taller rows; its Home content scrolls on shorter screens or
  with larger text instead of being cut off.
- **Make taskbar auto-hide work on every monitor.** The primary and secondary taskbars hide without reserving
  workspace and reappear at the bottom edge. Open taskbar menus, previews and keyboard-opened controls keep
  their taskbar visible; revealing it overlays windows without resizing them.
- **Keep amplified volume controls consistent.** The taskbar and Quick Settings use the same amplification
  preference and maximum as Sound settings. Scrolling up above 100% raises the volume when allowed; a request
  from an outdated control cannot turn an increase into a decrease after the limit changes elsewhere.
- **Restore GNOME Night Light in Quick Settings.** The tile uses GNOME's supported Night Light setting and
  follows whether it is enabled, including outside scheduled hours. Toggling it changes only the enabled key
  and respects managed settings.
- **Stop an update when its status cannot be saved.** The updater confirms the job and installation phase on
  disk before starting the installer. An active job lock also protects power and restart actions when the status
  is missing or outdated. Recovery detects and watches an already running installer before cleaning its source
  bundle, including an installer left behind by an older updater.

## 0.9.11

2026-11-27

- **Use the desktop's bottom and right edges for icons.** Spread leftover space between grid cells instead of
  leaving an unused strip beside the last column and above the taskbar. Saved cell coordinates and icon sizes
  stay the same; dragging and grid alignment use the same spacing, including with the auto-hide preference enabled.
  Reserve the taskbar only once when Mutter has already constrained the desktop to the available work area.
- **Keep edge placement consistent.** Drawing, dragging and placing new or pasted items use the same rounded
  grid boundaries, including fractional spacing. Icon size and text scaling retain their reserved tile footprint.
- **Verify placement and persistence.** Isolated GNOME tests cover real drags with all three icon sizes and
  100%, 150% and 200% text sizes, the actual taskbar boundary, free placement and saved positions after restarting
  only the test shell. Shared geometry tests also cover different logical screen scales and small work areas.

## 0.9.10

2026-11-27

- **Restore window snapping on affected fresh Ubuntu installs.** At the start of the WinPoint panel, repair the
  specific configuration where native edge snapping is off and both left/right tile shortcuts are empty. This
  restores dragging windows to screen edges and Win+Left/Right in WinPoint.
- **Keep existing snap setups.** The repair runs only in the WinPoint GNOME session. A bounded, read-only GNOME
  Shell check skips it when Tiling Assistant is active, changing state, or cannot be verified. Custom shortcut
  bindings and other configurations are left as they are.
- **Preserve GNOME's previous settings.** Verify the saved values before changing the three preferences; if a
  write fails, roll back only completed writes that still hold WinPoint's values. Choosing Ubuntu restores the
  recorded preferences when they still match WinPoint's managed values.
- **Cover the repair and recovery paths.** Regression tests cover the exact disabled profile, session and dry-run
  guards, Tiling Assistant states, saved-value restoration, partial-write rollback and refusal without a confirmed
  backup. The login-session mode files and external extension settings remain unchanged.

## 0.9.9

- **Kernel-assisted file transfers.** Explorer uses Linux's `copy_file_range` API between already-open files
  where supported, in chunks of at most 8 MiB. Other filesystems use a bounded buffered fallback at the current
  file offsets, with one reusable 1 MiB buffer per job. Short copies, interrupted operations and partially
  completed writes retain correct byte accounting; destination ownership is checked before writes.
- **Move replacements on the same filesystem without recopying their contents.** After the existing replace
  confirmation, eligible moves use rename with the existing destination checks and rollback safeguards.
  Cross-filesystem moves retain the validated copy-before-delete path; directory merges keep their existing rules.
- **Handle limited rename support on NTFS/FUSE mounts.** File and link replacements use exclusively writable
  staging and no-replace publication when the filesystem rejects Linux's no-replace rename flag. Unfinished
  private aliases are retained as recovery paths. Ordinary file and folder moves can use the validated
  copy-before-delete path. Merging existing folders keeps its earlier rules.
- **Keep the Windows-style transfer window and its controls.** The compact percentage bar, expanded green speed
  graph, details and folder links remain, together with pause, resume, cancel, replace, skip, keep both and retry.
  Cancellation and changed-file checks remain part of each bounded transfer step.

## 0.9.8

- **A separate file-transfer window.** Long copies, moves and pastes use a Windows-style progress window instead
  of the wide inline Explorer card. Switch between the compact percentage bar and expanded green speed graph,
  with the current file, remaining time and recursive item count. Source and destination folders are links.
- **Working pause, resume and cancel.** Controls affect only their own transfer. Closing the progress window or
  pressing Escape requests cancellation; minimising it keeps the transfer running. Closing the source Explorer
  does not interrupt it. Cancellation preserves completed items and detects changed partial destinations;
  cross-filesystem moves validate the copied destination before removing the source.
  Retried or discarded staging copies do not count twice toward completion; uncertain totals stay unknown.

- **Choose what happens when files already exist.** Explorer asks whether to replace, skip or keep both, with an
  option to apply the choice to later conflicts. Existing folders merge their contents; unrelated files stay
  in place. Recoverable errors offer retry, skip or cancel when retrying is safe.
- **Completed updates no longer remain stuck as running.** When the completed snapshot proves that the same
  update ended, an older unfinished task record cannot keep the progress screen or block WinPoint updates.
  Real active updates retain their safety checks.

## 0.9.7

- **Type in the taskbar, see results in Start.** The full search box is editable. Start mirrors the query while
  the caret stays in the taskbar; clearing, keyboard selection, Escape and switching between both fields retain
  the same search. Closing search releases the keyboard and preserves the chosen app's focus.
- **A clearer volume slider.** Quick Settings uses a compact light thumb with an accent centre, a subtle border
  and a thin track, with the existing keyboard controls and larger pointer target retained.
- **Keep external app helpers with their app in Task Manager.** Recognize the application from its windows and
  executable before using a launcher scope name. Helpers remain with the same app across launcher services;
  different apps stay separate, and each process contributes its memory once. Unidentified external launcher
  groups use “External apps” instead of “Win11 GNOME external”.
- **Activate the bundled Windows icons on a fresh install.** Select the Win11Shell icon aliases installed by
  WinPoint, with the matching light or dark variant. Separately installed Win11 themes remain a fallback.
- **Keep the taskbar visible when Start opens or closes.** Restore the compositor glass layers below their
  native windows before the next frame after GNOME restacks windows. Previously an idle callback could run
  one frame late, briefly covering the taskbar icons and tint with the glass background. The correction only
  restores layer order; it preserves the existing geometry, content snapshots and Start frame gates.

## 0.9.6

- **Glass shows the windows behind it.** Start, the taskbar and focused app glass compose cached window contents
  in stacking order, instead of showing only the wallpaper as in 0.9.5. Only visible underlying windows on the
  current desktop enter the source; the glass and its own client are excluded. Window updates refresh shared
  snapshots on demand, without reading the foreground framebuffer or changing global redraw flags.
- **No bare glass when Start opens or closes.** The native client enables the backdrop after painting its fresh
  opening frame. Delayed opening callbacks are cancelled by a close or another open. Compositor fades, hides and
  transforms suspend Start's independent backdrop immediately.

## 0.9.5

- **Compact Start profile photos.** A large or rectangular account picture stays inside the 32-pixel circle in
  Start's footer, without increasing the footer height or squeezing the account name.
- **Complete app groups in Task Manager.** Helpers in an application's service are included in that app's row
  instead of a separate background launcher group. This applies to all identified apps, including reparented
  helpers; different apps in a shared service follow their own process trees. Every process is counted once.
- **Stable glass backgrounds.** Frosted surfaces use a shared snapshot of the desktop on their monitor instead
  of reading the live foreground framebuffer. Hover, Start and dropdown updates cannot feed their own contents
  back into the blur. Desktop changes refresh the source; clipping is bounded at the taskbar edge. The global
  full-screen redraw workaround from 0.9.4 is removed. Glass now reflects the desktop rather than other app windows.

## 0.9.4

- **Clean glass around icons and menus.** While a frosted backdrop is active, redraw complete frames so the
  background blur cannot reuse old icon, text or dropdown pixels. This addresses square coloured halos and
  flickering on partial updates. It does not schedule continuous repaints while the desktop is idle, and restores
  the previous redraw setting when no backdrop remains.
- **Compact Start search results.** Glyph tiles keep their square size instead of stretching the detail icon and
  search rows to fill the available height. Includes rendered allocation checks for web, settings and app searches.
- Includes the Start-close session crash fix from 0.9.3.

## 0.9.3

- **Closing Start keeps the session running.** Fixed a GNOME/Mutter crash that could return you to the login
  screen when Start closed while a layout change was pending. WinPoint now stops repositioning the window as soon
  as Mutter starts removing it, and checks that it still belongs to a workspace before moving or resizing it.
- **Repeated open and close.** A regression reproduces the original Mutter assertion on 0.9.2 and checks closing
  with the Start button, Escape and a click outside while placement changes are pending.

## 0.9.2

This release includes the Settings integration and fixes from the unpublished 0.9.1 development version.

- **Easier install.** One line in a terminal and one password: the installer puts WinPoint in your home folder, adds
  it to the login screen next to Ubuntu and installs its system files for Update & recovery, all in one step. Sign
  out and WinPoint starts at the next sign-in, already chosen at the login screen. Your Ubuntu session keeps its own
  look, dock and extensions. An account that isn’t an administrator needs an administrator’s password.
- **English from the first line.** With `--lang en`, every message of a first install is in English, also around the
  password step. The password window itself follows Ubuntu’s language.
- **Uninstall with one command.** Sign in to Ubuntu and run `~/.local/bin/winpoint-uninstall`: one password removes
  WinPoint, its choice at the login screen and its system files, and GNOME gets its own look back. Your settings stay.
- **Always its own session.** A new install always gives WinPoint its own choice at the login screen; installing it
  inside your normal GNOME session is no longer offered. Installs made that way keep getting updates; installing
  over one with the line moves WinPoint to its own session.
- **Update with one click.** On 0.9.0 or the 0.9.1 development version, **Download and install** in Settings › Update & recovery installs 0.9.2;
  restart WinPoint or sign out to finish, as the page says.

- **More Settings controls.** Display, sound, power, devices, networking, accounts, language, accessibility and privacy
  use GNOME's settings and services in Windows-style pages. Hardware and installed services decide which controls
  are available; Settings and Start share the same page list and capability requirements.
- **Input and accessibility.** Mouse and touchpad options, tablet/touchscreen mapping, input languages, shortcuts,
  magnifier, screen reader and keyboard/mouse accessibility have their own pages. Related writes are checked
  together, shortcut replacement preserves unrelated bindings, and reset protects shortcuts held by WinPoint.
- **Display, sound and power.** Change supported display layouts with a keep/revert question, configure sound devices
  and app volumes, and choose supported battery and power options. Theme wallpapers keep their light/dark pairing;
  switching to a built-in wallpaper clears an obsolete dark-path override.
- **Network and sharing.** Edit Wi-Fi/Ethernet connections, common VPN profiles, proxy and mobile-network settings,
  configure a hotspot and use supported GNOME remote-desktop, SSH and media-sharing services. Confirmation dialogs
  and credentials follow their service's rules. VPN file import saves with NetworkManager's interactive authorization,
  and APN credentials also apply to the attach bearer. Optional-plugin and real-hardware limits are documented.
- **Accounts, language and privacy.** Account and sign-in pages, language and regional format, app permissions,
  notifications, diagnostics and search settings expose the supported GNOME functions. Changes made elsewhere
  update open controls, and managed or read-only settings remain protected.
- **A taskbar on each display.** Additional displays get their own taskbar and desktop. Taskbars default to the
  current desktop's windows, while Alt+Tab initially follows GNOME's existing preference. The tray can show the
  weekday, battery percentage and the active input language when several keyboards are configured.
- **Compact media controls.** Large album artwork stays within the quick-settings card instead of stretching the
  panel across the screen. Dialog buttons, header switches and navigation breadcrumbs have dedicated regressions.


## 0.9.0

- **Version number and update check.** WinPoint now has a version number, and it checks GitHub for a new release
  once a day. Settings › Update & recovery shows whether you’re up to date, with a **Check for updates** button.
  When a new version is out, you get one notification, and the page links to its release notes and download. You
  can turn the daily check off in Update & recovery › Advanced options.
- **Updates with one click.** **Download and install** in Settings › Update & recovery downloads the new release from
  GitHub, checks it against GitHub’s checksum and installs it; restart WinPoint or sign out to finish. Nothing is
  installed without that click.
- **Smoother taskbar.** Clicks on the window behind an open flyout work again, and a flyout closes when you click
  elsewhere. The taskbar and Start no longer jump when a tray icon changes, menus of tray icons reach their app again,
  and the desktop no longer stutters every few seconds.
- **Back after the lock screen.** The taskbar and Start’s frosted glass come back after you lock and unlock.
- **Coloured small icons.** Folders, drives and This PC are in colour at small sizes too, in File Explorer’s
  navigation pane and file list and in Alles.
- **Minimise into the taskbar.** A minimised window shrinks into its taskbar button, as on Windows.
