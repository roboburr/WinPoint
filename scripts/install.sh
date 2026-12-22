#!/usr/bin/env bash
# User-local installation, compiling the content of a source release on this computer first.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PYTHON=(/usr/bin/python3 -E -s -B)
# The installer's preflight and help stay read-only. Validate the argument list before any build.
for arg in "$@"; do
    case "$arg" in
        --check|-h|--help) exec "${PYTHON[@]}" "$ROOT/scripts/install.py" "$ROOT" "$@" ;;
    esac
done
"${PYTHON[@]}" -c 'import sys; sys.path.insert(0, sys.argv[1]); import install; install.parse_arguments(sys.argv[2:])' "$ROOT/scripts" "$@"
lang_next=0
for arg in "$@"; do
    if [[ "$lang_next" = 1 ]]; then
        export WIN11_LANG="${arg,,}"
        lang_next=0
    else
        case "$arg" in
            --lang) lang_next=1 ;;
            --lang=*) lang="${arg#--lang=}"; export WIN11_LANG="${lang,,}" ;;
        esac
    fi
done
# Check for the older desktop before spending time compiling. The supervisor can temporarily
# pause its shell after explicit permission, and restore it if installation does not succeed.
if [[ "${WINPOINT_LEGACY_PAUSE_SUPERVISED:-}" != 1 ]]; then
    exec "${PYTHON[@]}" "$ROOT/scripts/upgrade_pause.py" --lang "${WIN11_LANG:-auto}" -- /bin/bash "$ROOT/scripts/install.sh" "$@"
fi
# A developer checkout may use its explicit local build directory. Official source releases always
# pass through the local compiler and install.py checks the resulting generation before any changes.
if [[ -e "$ROOT/SOURCE.json" || -L "$ROOT/SOURCE.json" || ( -z "${WIN11_BUILD_DIR:-}" && ! -x "$ROOT/target/release/winp-panel" ) ]]; then
    if [[ "${WINPOINT_SETUP_GUI:-}" = 1 ]]; then printf '%s\n' 'WINPOINT_STAGE building'; fi
    "${PYTHON[@]}" "$ROOT/scripts/build-source.py" --source-root "$ROOT" --output "$ROOT/bin" --install-dependencies
    export WIN11_BUILD_DIR="$ROOT/bin"
    unset WIN11_NATIVE_BUILD_DIR
fi
if [[ -n "${WINPOINT_SETUP_CANCEL_FILE:-}" && -e "$WINPOINT_SETUP_CANCEL_FILE" ]]; then exit 130; fi
if [[ "${WINPOINT_SETUP_GUI:-}" = 1 ]]; then printf '%s\n' 'WINPOINT_STAGE installing'; fi
exec "${PYTHON[@]}" "$ROOT/scripts/install.py" "$ROOT" "$@"
