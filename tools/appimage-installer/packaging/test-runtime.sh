#!/usr/bin/env bash
set -euo pipefail
os=$1
source "$SOURCES/packaging/native.sh"
cd "$WORK"
mkdir -p checks
(cd artifact && sha256sum --check "$image.sha256" && chmod +x "$image")
mkdir -p test-runtime
(cd test-runtime && "../artifact/$image" --appimage-extract)
exe="test-runtime/squashfs-root/usr/lib/winpoint-installer/setup"
file "$exe" | tee checks/binary.txt
check_native "$exe"
check_native "artifact/$image"
readelf -d "$exe" | tee checks/dynamic.txt
grep -qF 'libgtk-4.so.1' checks/dynamic.txt
! grep -Eq 'RUNPATH|RPATH' checks/dynamic.txt || exit 1
readelf --version-info "$exe" | tee checks/versions.txt
ldd -r "$exe" | tee checks/libraries.txt
! grep -Eq 'not found|undefined symbol' checks/libraries.txt || exit 1
/usr/bin/python3 --version
"artifact/$image" --appimage-extract-and-run --self-test
# Exercise the packaged automatic path before running the native GTK checks.
# No user-supplied extraction flags. The relevant mount helper cannot succeed.
image_path="$WORK/artifact/$image"
"$image_path" --appimage-version 2>&1 | grep -Fx 'AppImage runtime version: dd6cebe+winpoint.1'
test "$("$image_path" --appimage-offset)" = "$(wc -c < "$WORK/runtime/$runtime")"
scratch=$(mktemp -d "$WORK/fallback test.XXXXXX")
env -u APPIMAGE_EXTRACT_AND_RUN -u NO_CLEANUP TMPDIR="$scratch" VERBOSE=1 FUSERMOUNT_PROG=/bin/false \
    timeout 15 "$image_path" --self-test > checks/automatic-fallback.log 2>&1
grep -F 'FUSE unavailable, using private extraction' checks/automatic-fallback.log
test "$(grep -Fc 'WinPoint Setup OK' checks/automatic-fallback.log)" = 1
test -z "$(ls -A "$scratch")"
rmdir "$scratch"
tmp=$(mktemp -d)
mkdir -m 700 "$tmp/runtime"
cp "artifact/$image" "$tmp/$image"
cp "$SOURCES/packaging/smoke.sh" "$tmp/"
as_user=()
if [[ $EUID -eq 0 ]]; then
    chown -R nobody "$tmp"
    as_user=(runuser -u nobody --)
fi
cd "$tmp"
cleanup() {
    if [[ -d "$tmp/screenshots" ]]; then cp -a "$tmp/screenshots" "$WORK/checks/"; fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT
timeout 75s "${as_user[@]}" env HOME="$tmp" XDG_RUNTIME_DIR="$tmp/runtime" \
    xvfb-run -a -s '-screen 0 1240x936x24 -nolisten tcp' dbus-run-session -- bash ./smoke.sh "$os"
