#!/usr/bin/env bash
# Non-root X11 session only. The real backend must refuse X11. The success-path
# fixture lives only inside a private copy and never invokes the real installer.
set -euo pipefail
export GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none XDG_SESSION_TYPE=x11
export SHELL=/bin/bash
unset WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE
cd "$HOME"
name="WinPoint-Installer-$(uname -m).AppImage"
mkdir -p screenshots
run_case() {
    local shot=$1 title=$2
    shift 2
    local pid id='' status
    "$@" >"screenshots/$shot.log" 2>&1 &
    pid=$!
    for _ in {1..100}; do
        if id=$(xdotool search --onlyvisible --name "^$title$" 2>/dev/null | head -n1) && [[ -n $id ]]; then break; fi
        kill -0 "$pid" 2>/dev/null || { cat "screenshots/$shot.log"; return 1; }
        sleep .1
    done
    [[ -n $id ]] || { cat "screenshots/$shot.log"; return 1; }
    xdotool windowfocus --sync "$id"
    sleep 1.5
    xdotool getwindowgeometry "$id"
    if command -v scrot >/dev/null; then
        scrot -o "screenshots/$shot.png"
        test -s "screenshots/$shot.png"
    fi
    xdotool key Escape
    for _ in {1..45}; do kill -0 "$pid" 2>/dev/null || break; sleep .1; done
    if kill -0 "$pid" 2>/dev/null; then
        cat "screenshots/$shot.log"
        kill "$pid" || :
        echo "Window did not close on Escape" >&2
        return 1
    fi
    status=0
    wait "$pid" || status=$?
    cat "screenshots/$shot.log"
    test "$status" = 0
    echo "$shot exited normally"
}
"./$name" --appimage-extract >/dev/null
set +e
script -qefc '/usr/bin/python3 -I -B squashfs-root/usr/lib/winpoint-installer/backend.py probe --lang en' /dev/null > screenshots/probe.log
status=$?
set -e
test "$status" = 1
grep 'WINPOINT_ERROR .*Wayland' screenshots/probe.log
run_case denied-nl 'WinPoint installeren' env -u APPIMAGE_EXTRACT_AND_RUN FUSERMOUNT_PROG=/bin/false "./$name" --lang nl
if [[ $1 == ubuntu ]]; then
    cp -a squashfs-root "Mock AppDir"
    cat > "Mock AppDir/usr/lib/winpoint-installer/backend.py" <<'PY'
import sys
if sys.argv[1] == "probe":
    print("WINPOINT_PROBE_OK ubuntu",flush=True)
else:
    raise SystemExit("Installing anything in a screenshot job is forbidden")
PY
    run_case ready-en 'WinPoint Setup' "Mock AppDir/AppRun" --lang en
    cp -a squashfs-root "Messages AppDir"
    cat > "Messages AppDir/usr/lib/winpoint-installer/backend.py" <<'PY'
import sys, time
if sys.argv[1] == "probe":
    print("WINPOINT_PROBE_OK hyprland", flush=True)
else:
    for stage in ("checking", "downloading", "extracting", "installing"):
        print("WINPOINT_STAGE", stage, flush=True)
    print("WINPOINT_NOTICE Geen meegeleverde Acrylic-plug-in past bij deze Hyprland-versie. WinPoint bouwt de plug-in op deze computer.", flush=True)
    time.sleep(2)
    print("WINPOINT_WARNING De Acrylic-plug-in kon niet worden gebouwd. WinPoint gebruikt gewone Hyprland-blur. Wacht op een volgende WinPoint-update voor een compatibele plug-in.", flush=True)
    print("WINPOINT_STAGE completed", flush=True)
PY
    mkdir -p mock-prefix/bin
    cat > mock-prefix/bin/winpoint-hyprland <<'SH'
#!/bin/sh
test "$#" = 1 && test "$1" = --session-on || exit 90
printf '%s\n' "$1" > "$HOME/session-started"
printf 'on\n'
SH
    chmod +x mock-prefix/bin/winpoint-hyprland
    WIN11_INSTALL_PREFIX="$HOME/mock-prefix" "Messages AppDir/AppRun" --lang nl > screenshots/messages.log 2>&1 &
    pid=$!
    id=''
    for _ in {1..100}; do
        if id=$(xdotool search --onlyvisible --name '^WinPoint installeren$' 2>/dev/null | head -n1) && [[ -n $id ]]; then break; fi
        kill -0 "$pid" 2>/dev/null || { cat screenshots/messages.log; exit 1; }
        sleep .1
    done
    [[ -n $id ]]
    xdotool windowfocus --sync "$id"
    sleep .8
    xdotool key Return
    sleep 1
    scrot -o screenshots/local-build-nl.png
    sleep 2.5
    scrot -o screenshots/plugin-warning-nl.png
    xdotool key Return
    for _ in {1..45}; do kill -0 "$pid" 2>/dev/null || break; sleep .1; done
    if kill -0 "$pid" 2>/dev/null; then
        kill "$pid" || :
        echo 'Message fixture did not finish normally' >&2
        exit 1
    fi
    wait "$pid"
    grep -Fx -- --session-on "$HOME/session-started"
    cp -a squashfs-root "Startup tests"
    bad="Startup tests/AppRun"
    bin="Startup tests/usr/lib/winpoint-installer"
    # The native wizard opens even when Python still has to be installed.
    ! grep -F /usr/bin/python3 "$bad" || exit 1
    "$bad" --self-test
    printf '#!/bin/sh\nexit 127\n' > "$bin/setup"
    if LANG=nl_NL.UTF-8 "$bad" --self-test 2>screenshots/missing-gtk.log; then exit 1; fi
    grep -F 'GTK 4' screenshots/missing-gtk.log
    rm "$bin/bootstrap.py"
    if "$bad" --self-test 2>screenshots/missing-backend.log; then exit 1; fi
    grep -F 'incomplete' screenshots/missing-backend.log
fi
