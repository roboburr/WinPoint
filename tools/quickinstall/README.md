# Quick installation from a terminal

`install.sh` is the standalone script offered on winpoint.nl. `website-command.txt` contains the browser copy command. The live site still serves the previous installer until the first source release is published.

Run the new script as an ordinary user in a supported Wayland session with `sh ./install.sh`. Use `--lang nl` or `--lang en` to select the language. The script checks the OS, session and native x86-64 or ARM64 environment. When essential tools are missing it asks permission before adding packages. WinPoint and the optional Hyprland plugin compile locally.

The terminal script and graphical setup share the download verifier. Both use the latest stable release’s `winpoint-V-source.tar.gz`, compare its size and SHA-256 with GitHub’s asset data and check its matching `.sha256`. The archive must contain the release version and commit in `SOURCE.json`. A release without the source asset cannot install through this script.

For the first upgrade from WinPoint 0.9.50 or earlier, run a source installer once. The older built-in updater expects a binary archive for each CPU. Your existing settings stay in place.

## Development

Keep the embedded Python verifier identical to `../appimage-installer/bootstrap.py`. The graphical script generator checks this. Run the offline suite from the repository root.

```sh
python3 -B -m unittest discover -s tools/quickinstall -v
```

The tests use local fixtures for package management, downloads and the child installer. Validate real desktop installation separately on each supported platform.
