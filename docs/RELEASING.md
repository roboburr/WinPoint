# Publishing WinPoint from source

Ubuntu and Omarchy use the same stable source release on x86-64 and ARM64.

## Branches and update channel

Develop on `main`, target contributions at `main` and validate release candidates on `release/vX.Y.Z`. The default branch `stable` tracks the exact commit of the latest tested stable release. Normal Git clones use `stable`; developers can clone with `--branch main`. The updater reads published stable GitHub releases with a `vX.Y.Z` tag, so commits on `main` and unpublished release candidates are unavailable to installed users.

## Release inputs

1. Run `python3 -B tools/release.py bump X.Y.Z`. Move the completed changes into `## X.Y.Z` in `CHANGELOG.md`, review both README files and remove the development notice when the first source release is ready. Run `python3 -B tools/release.py check X.Y.Z`. Commit only the approved changes.
2. Run the release checks against the exact candidate revision. The source workflow exports one commit. The native and setup workflows compile on x86-64 and ARM64 for validation only. Keep the results on the runners. On a shared development machine use the heavy-task guard for local builds.
3. Exercise the source archive, quick terminal installer, graphical wizard, upgrade and removal in disposable sessions on both desktops and both architectures. Test the one-time migration from 0.9.50. Include missing dependencies, denied permissions, interrupted builds and recovery after a failed Hyprland plugin build. Keep the user's session untouched.
4. Once the tested release commit is on `main`, run `python3 -B tools/release.py build X.Y.Z` in a clean checkout with all release tags. Review the system file comparison against the preceding tag. If session or system files changed, direct users to the manual install route. The tool writes `dist/notes-X.Y.Z.md` and prints commands for review. It never uploads anything.

For an offline development package use `python3 -B tools/release.py package --source HEAD` or `./scripts/package.sh`. This skips the tag checks and publication instructions. An offline build with `build X.Y.Z --offline` still checks local tags. Confirm the remote tag is free before publication.

## Four release assets

| File | Contents |
| --- | --- |
| `winpoint-X.Y.Z-source.tar.gz` | One `winpoint-X.Y.Z/` directory with `SOURCE.json`, Rust workspaces and lockfiles, scripts, setup sources, GNOME extension, Acrylic sources, vendor assets and licences |
| `winpoint-X.Y.Z-source.tar.gz.sha256` | SHA-256 and exact archive name |
| `WinPoint-Installer.sh` | Portable graphical bootstrap that builds the GTK wizard on the user’s computer |
| `WinPoint-Installer.sh.sha256` | SHA-256 and exact wizard script name |

The release tool exports tracked inputs from Git, checks the version, verifies both UI and icon manifests and checks required licences. It refuses bundled executables, prebuilt plugin directories, caches and AppImages. `host/src/bin/` contains Rust sources. GitHub’s automatically generated archives lack `SOURCE.json` and cannot substitute for the named package.

Use the commands printed by the tool to tag the exact reviewed commit and upload these four files to a **draft**. Verify the tag, each asset’s exact byte count and GitHub’s SHA-256 digest against the local files, including both checksum files. Recheck both pairs with `sha256sum -c`. The final command fast-forwards `stable` to the verified commit and publishes the release as the latest stable version. Check that the remote `stable` ref, the release tag’s commit, and the published source metadata all agree, then check `repos/roboburr/WinPoint/releases/latest` and both download paths. Older updaters require a one-time run of the source installer. Keep that instruction prominent in the release notes.

## Website

Back up the active `VPS/winpoint` source checkout and live site. Check the expected hashes first. Update winpoint.nl in the same release pass. Keep the three routes distinct. Offer `WinPoint-Installer.sh` and its checksum for graphical setup, the matching `tools/quickinstall/install.sh` for terminal setup, and the universal source archive plus checksum for manual setup. Show the common architecture support, local build requirements and migration instructions. Remove old binary download links and update both PDF guides.

Synchronise version labels, actual sizes, JSON-LD, release notes, install commands and `/changelog.html` with the published release. Keep RAM results tied to their measured build and preserve licence information. Build the static site, replace only reviewed files atomically, and verify HTTPS downloads, checksums, desktop and mobile layouts and copy controls. Caddy serves these files without a restart. Publishing never installs WinPoint or signs users out.
