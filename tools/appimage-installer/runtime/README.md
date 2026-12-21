# WinPoint Type 2 runtime

WinPoint Setup uses the [AppImage Type 2 runtime, 20251108](https://github.com/AppImage/type2-runtime/tree/dd6cebedcbddde9c82f89b011e8e1d40b6e43868) with [winpoint.patch](winpoint.patch). The [upstream licence and dependency notices](../packaging/AppImage-Runtime-LICENSE) ship inside the AppImage. The native static PIE reports `dd6cebe+winpoint.1` for `--appimage-version`. The build checks its ELF architecture and verifies that it has no dynamic loader or external shared library dependencies.

## Launch behaviour

The parent waits for a one-byte signal from the FUSE mount process. A successful mount takes the original path. If the pipe closes before that signal and the child was reaped, Setup extracts the embedded filesystem into a fresh private directory and starts AppRun once. A failure from AppRun never triggers a retry. The explicit `--appimage-mount` operation and external `TARGET_APPIMAGE` mode never trigger automatic extraction.

The fallback needs a writable location that permits execution, normally `/tmp`. A usable absolute `TMPDIR` overrides that path. The parent removes the private directory after the child exits, including nonzero exits. Forced termination of the parent can leave the directory behind. The explicit `--appimage-extract-and-run` and `APPIMAGE_EXTRACT_AND_RUN=1` options use the same private path. For diagnosis, `VERBOSE=1` reports the fallback and `NO_CLEANUP=1` retains extracted files.

## Rebuilding the runtime

On native ARM64 or x86-64 Linux with Bash, Docker, Git, curl and GNU coreutils, start in `tools/appimage-installer` and provide an empty output directory.

```bash
bash runtime/rebuild.sh /tmp/winpoint-runtime-build
(cd /tmp/winpoint-runtime-build && sha256sum --check runtime.sha256)
```

The script verifies the upstream commit and licence, then builds inside the pinned Alpine 3.21 container. It uses upstream's libfuse patch and build script. [compile.sh](compile.sh) verifies the [libfuse 3.15.0](https://github.com/libfuse/libfuse/releases/tag/fuse-3.15.0) and [squashfuse 0.5.2](https://github.com/vasi/squashfuse/tree/0.5.2) archives before compiling them. Each build records the Alpine package versions in `apk-info.txt` next to the runtime digest and ELF inspection. Alpine repositories can change over time, so separate builds may use different compilers or libraries. The workflow retains these records with the installer artifact.

The packaged test disables the mount helper, runs the self-test without extraction flags, requires one successful invocation and verifies cleanup. The GTK refusal test also launches the AppImage with the mount helper disabled.
