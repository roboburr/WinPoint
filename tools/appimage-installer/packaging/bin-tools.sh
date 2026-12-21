#!/usr/bin/env bash
# Download the archived AppImageKit tools only. Neither continuous builds nor embedded fetches.
set -euo pipefail
source packaging/native.sh
: "${WORK:?}"
mkdir -p "$WORK/downloads"
fetch() {
    local file="$WORK/downloads/$1" url="$2" digest="$3"
    if [[ ! -f $file ]]; then
        curl --fail --location --silent --show-error --retry 3 --connect-timeout 15 --max-time 120 \
             --proto '=https' --proto-redir '=https' --output "$file" "$url"
    fi
    printf '%s  %s\n' "$digest" "$file" | sha256sum --check -
    chmod 0755 "$file"
}
fetch "appimagetool-$arch" "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" "$tool_digest"
check_native "$WORK/downloads/appimagetool-$arch"
printf '%s\n' 'aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1  packaging/AppImage-Runtime-LICENSE' | sha256sum --check -
# Build the patched runtime from pinned sources rather than shipping a foreign ELF.
bash runtime/rebuild.sh "$WORK/runtime"
(cd "$WORK/runtime" && sha256sum --check runtime.sha256)
check_native "$WORK/runtime/$runtime"
