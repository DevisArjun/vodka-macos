#!/bin/sh
# Build only the compatible server from a local CrossOver Wine source tree.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd -P)"
src="${WINE_SOURCE:-$ROOT/../WinMac/target/wineserver-build/sources/wine}"
patch_file="${VIEW_TREE_PATCH:-$ROOT/../macbox-gdk-srt54558/tools/macos/patches/wineserver-view-tree.patch}"
base="$ROOT/target/macos/wine-view-tree"
export PATH="/opt/homebrew/opt/bison/bin:$PATH"
if [ ! -f "$base/source/server/mapping.c" ]; then
    test -f "$src/server/mapping.c" && test -f "$patch_file" || {
        echo "Set WINE_SOURCE and VIEW_TREE_PATCH for CrossOver 26.3.0" >&2
        exit 1
    }
    mkdir -p "$base"
    cp -R "$src" "$base/source"
fi
if ! grep -q init_mapped_views "$base/source/server/mapping.c"; then
    patch --batch -d "$base/source" -p1 < "$patch_file"
fi
mkdir -p "$base/build"
cd "$base/build"
if ! grep -qs "^HOST_ARCH = x86_64$" Makefile; then
    CC='clang -arch x86_64' CFLAGS=-O2 arch -x86_64 /bin/sh "$base/source/configure" --enable-win64 \
        --without-x --without-freetype --without-gnutls --without-oss --without-alsa \
        --without-pulse --without-cups --without-sane --without-v4l2 --without-gstreamer \
        --without-vulkan --without-opengl --without-opencl --without-dbus --without-udev \
        --without-sdl --without-krb5 --without-netapi --without-pcsclite --without-usb \
        --without-wayland --disable-tests
fi
make -j"${VODKA_SERVER_JOBS:-3}" server/wineserver
mkdir -p nls
cp "$base/source/nls/l_intl.nls" nls/l_intl.nls
nm server/wineserver | grep _init_mapped_views
server/wineserver --version
