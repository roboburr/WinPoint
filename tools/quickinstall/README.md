# Quick installation from a terminal

`install.sh` is the development source for the standalone terminal download. The example in `website-command.txt` still points at the public site. Committing these files does not update that site.

The bootstrap chooses the latest stable WinPoint package for the native Linux ABI. It checks the release metadata, the matching checksum file and the ELF headers in the archive before launching the installer. ARM64 requires a native 64-bit user environment and a `winpoint-VERSION-linux-aarch64.tar.gz` release asset. There is no emulation or fallback to another architecture.

Run the offline tests from the repository root with

```sh
python3 -B -m unittest discover -s tools/quickinstall -v
```

The tests simulate Ubuntu GNOME and Arch-based Hyprland sessions. They use local fixtures for package management, downloads and the child installer. Passing these tests does not establish hardware or desktop compatibility.
