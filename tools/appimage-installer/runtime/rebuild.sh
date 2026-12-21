#!/usr/bin/env bash
# Build the pinned static Type 2 runtime in an isolated Alpine container.
# No source or binary is modified in the worktree.
set -euo pipefail
out=$(realpath -m "${1:?Pass an empty output directory}")
mkdir -p "$out"
test -z "$(ls -A "$out")"
cd "$(dirname "$0")"
base=$PWD
source ../packaging/native.sh
echo "42a22748d60216a0d0be959a662de45381143df0358896f97e3d7f33927dc948  winpoint.patch" | sha256sum --check -
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
git -c advice.detachedHead=false clone --depth 1 --branch 20251108 https://github.com/AppImage/type2-runtime.git upstream
test "$(git -C upstream rev-parse HEAD)" = dd6cebedcbddde9c82f89b011e8e1d40b6e43868
cmp upstream/LICENSE "$base/../packaging/AppImage-Runtime-LICENSE"
mkdir -p input/runtime result
cp -R upstream/src input/runtime/
cp upstream/patches/libfuse/mount.c.diff upstream/scripts/build-runtime.sh "$base/compile.sh" input/
cp "$base/winpoint.patch" input/runtime/
fetch() {
    curl --fail --location --silent --show-error --retry 3 --connect-timeout 15 --max-time 120 \
        --proto '=https' --proto-redir '=https' --output "input/$1" "$2"
}
fetch fuse-3.15.0.tar.xz 'https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz'
fetch 0.5.2.tar.gz 'https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz'
docker run --rm --cpus=1.5 --memory=768m -v "$PWD/input:/in:ro" -v "$PWD/result:/result" \
    alpine:3.21@sha256:bc21487101ae47172509130ee1092cc273a831968d64b617776d1f69c81e42ab sh /in/compile.sh
check_native "result/$runtime"
test "$(od -An -j8 -N3 -tx1 "result/$runtime" | tr -d ' ')" = 414902
readelf -l -d "result/$runtime" > result/elf.txt
if grep -Eq 'INTERP|NEEDED' result/elf.txt; then
    echo "Expected a static AppImage runtime" >&2
    exit 1
fi
cp "result/$runtime" result/apk-info.txt result/elf.txt "$out/"
(cd "$out" && sha256sum "$runtime" | tee runtime.sha256)
