#!/usr/bin/env bash
# Run from the installer source directory. SETUP_BINARY is the already compiled GUI.
set -euo pipefail
: "${SETUP_BINARY:?}" "${PROJECT_ROOT:?}" "${WORK:?}"
source packaging/native.sh
test ! -e "$WORK/AppDir"
check_native "$SETUP_BINARY"
test -f "$SETUP_BINARY" && test -x "$SETUP_BINARY"
test -f "$PROJECT_ROOT/logo-circle.png"
printf '%s  %s\n' a210fcaa3f3c247065c464f367d41b108505e016062967c2ad03081f1d84f32b "$PROJECT_ROOT/logo-circle.png" | sha256sum -c -
bash packaging/bin-tools.sh
app="$WORK/AppDir"
mkdir -p "$WORK/artifact" "$app/usr/bin" "$app/usr/lib/winpoint-installer"
id=nl.winpoint.Installer
install -m 755 packaging/AppRun "$app/"
install -m 755 "$SETUP_BINARY" "$app/usr/lib/winpoint-installer/setup"
install -m 644 backend.py bootstrap.py "$app/usr/lib/winpoint-installer/"
ln -s ../lib/winpoint-installer/setup "$app/usr/bin/winpoint-setup"
install -Dm 644 "packaging/$id.desktop" "$app/usr/share/applications/$id.desktop"
install -Dm 644 "packaging/$id.metainfo.xml" "$app/usr/share/metainfo/$id.metainfo.xml"
install -Dm 644 "$PROJECT_ROOT/logo-circle.png" "$app/usr/share/icons/hicolor/256x256/apps/winpoint.png"
install -Dm 644 "$PROJECT_ROOT/LICENSE" "$app/usr/share/doc/winpoint-installer/LICENSE"
install -m 644 packaging/AppImage-Runtime-LICENSE "$app/usr/share/doc/winpoint-installer/"
install -m 644 "packaging/$id.desktop" "$app/"
install -m 644 "$PROJECT_ROOT/logo-circle.png" "$app/winpoint.png"
desktop-file-validate "$app/$id.desktop"
appstreamcli validate --no-net "$app/usr/share/metainfo/$id.metainfo.xml"
name="$image"
outfile="$WORK/artifact/$name"
ARCH="$arch" "$WORK/downloads/appimagetool-$arch" --appimage-extract-and-run --no-appstream \
    --runtime-file "$WORK/runtime/$runtime" --mksquashfs-opt=-processors --mksquashfs-opt=1 "$app" "$outfile"
check_native "$outfile"
chmod 0755 "$outfile"
test "$("$outfile" --appimage-offset)" = "$(wc -c < "$WORK/runtime/$runtime")"
(cd "$WORK/artifact" && sha256sum "$name" >"$name.sha256" && sha256sum --check "$name.sha256")
mkdir -p "$WORK/extracted"
(cd "$WORK/extracted" && "$outfile" --appimage-extract)
root="$WORK/extracted/squashfs-root"
test "$(od -An -j8 -N3 -tx1 "$outfile" | tr -d ' ')" = 414902
for f in AppRun winpoint.png "$id.desktop" usr/lib/winpoint-installer/{setup,backend.py,bootstrap.py}; do
    cmp "$app/$f" "$root/$f"
done
test -x "$root/AppRun"
test -x "$root/usr/lib/winpoint-installer/setup"
test -e "$root/usr/bin/winpoint-setup"
test "$(find "$root/usr/lib/winpoint-installer" -type f | wc -l)" = 3
"$root/AppRun" --help
"$root/AppRun" --self-test
"$outfile" --appimage-extract-and-run --self-test
