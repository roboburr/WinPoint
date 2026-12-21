#!/bin/sh
set -eu
apk add --no-cache bash gcc make musl-dev binutils pkgconf linux-headers automake autoconf libtool meson ninja zstd-dev zstd-static zlib-dev zlib-static mimalloc-dev patch xz perl file util-linux eudev-dev gettext-dev clang >/tmp/apk.log
tail -1 /tmp/apk.log
cd /in
sha256sum -c <<'END'
70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0  fuse-3.15.0.tar.xz
db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3  0.5.2.tar.gz
END
cd /tmp
tar xf /in/fuse-3.15.0.tar.xz
cd fuse-3.15.0
patch -p1 < /in/mount.c.diff
meson setup --prefix=/usr build -Ddefault_library=static -Dexamples=false -Dtests=false
ninja -C build -j 2 install
cd /tmp
tar xf /in/0.5.2.tar.gz
cd squashfuse-0.5.2
export CFLAGS="-ffunction-sections -fdata-sections -Os"
./autogen.sh
./configure LDFLAGS=-static
make -j2
make install
/usr/bin/install -c -m 644 ./*.h '/usr/local/include/squashfuse'
apk info -vv > /result/apk-info.txt
cd /tmp
cp -R /in/runtime/src .
patch -p1 < /in/runtime/winpoint.patch
echo 'dd6cebe+winpoint.1' > src/runtime/version
bash /in/build-runtime.sh
arch=$(uname -m)
test "$arch" = "$(apk --print-arch)"
cp "out/runtime-$arch" /result/
chmod 755 "/result/runtime-$arch"
sha256sum "/result/runtime-$arch"
