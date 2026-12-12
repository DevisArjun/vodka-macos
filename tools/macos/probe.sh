#!/bin/sh
set -eu
. "$(dirname "$0")/env.sh"
export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
mkdir -p "$(dirname "$WINEPREFIX")" "$ROOT/target/macos"
/usr/bin/clang -Wall -Wextra -fobjc-arc -framework Metal -framework MetalFX -framework Foundation \
    "$ROOT/tools/macos/metal-probe.m" -o "$ROOT/target/macos/metal-probe"
"$ROOT/target/macos/metal-probe"
"$WINE" --version
echo "D3DMetal $metal_version from $WINE_LIB"
x86_64-w64-mingw32-gcc -Wall -O2 "$ROOT/tools/macos/probe.c" -o "$ROOT/target/macos/probe.exe" -ld3d12 -ldxgi
exec "$WINE" "$ROOT/target/macos/probe.exe"
