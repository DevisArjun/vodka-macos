#!/bin/sh
set -eu
. "$(dirname "$0")/env.sh"
if [ "${VODKA_CROSSARCH:-0}" = 1 ]; then
    export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-crossarch-test}"
else
    export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
fi
mkdir -p "$(dirname "$WINEPREFIX")" "$ROOT/target/macos"
if [ "${1:-}" = --lighting ]; then
    fxc="$(cd "$ROOT/tools/macos" && /usr/bin/python3 -B -c 'import setup; print(setup.compiler(True))')"
    stage="$(mktemp -d /tmp/vodka-lighting.XXXXXX)"
    trap 'rm -f "$stage/d3dcompiler_47.dll" "$stage/lighting-probe.exe"; rmdir "$stage"' EXIT
    cp "$fxc" "$stage/d3dcompiler_47.dll"
    x86_64-w64-mingw32-gcc -Wall -Wextra -O2 "$ROOT/tools/macos/lighting-probe.c" \
        -o "$stage/lighting-probe.exe" -ld3d12 -ldxgi -ld3dcompiler_47
    export D3DM_MTL4="${D3DM_MTL4:-0}" WINEDLLOVERRIDES="d3dcompiler_47=n,b;$WINEDLLOVERRIDES"
    echo "Testing packed lighting with D3DMetal $metal_version, D3DM_MTL4=$D3DM_MTL4"
    /usr/bin/python3 -B - "$WINE" "$stage/lighting-probe.exe" <<'PY'
import os
import subprocess
import sys

cmd = [sys.argv[1]]
wrapper = os.environ.get("WINE_WRAPPER") or os.environ.get("WINEWRAPPER")
if wrapper and os.path.isfile(wrapper):
    cmd += [wrapper, "--run", "--"]
cmd.append(sys.argv[2])
try:
    result = subprocess.run(cmd, stdout=subprocess.PIPE, timeout=25)
except subprocess.TimeoutExpired:
    sys.exit("Packed lighting probe timed out")
sys.stdout.buffer.write(result.stdout)
lines = result.stdout.splitlines()
if result.returncode or lines.count(b"Packed lighting passed") != 1:
    sys.exit(1)
if os.environ.get("LARP_MACOS_LIGHTING_VIEWS") == "extended":
    for pixels, shape in [(256, "2D"), (256, "2D + render target"), (256, "four mips"),
                          (1024, "volume"), (384, "cube")]:
        if f"Lighting views: {pixels} sampled pixels matched ({shape})".encode() not in lines:
            sys.exit("Packed lighting probe did not confirm all texture shapes")
PY
    exit 0
fi
/usr/bin/clang -Wall -Wextra -fobjc-arc -framework Metal -framework MetalFX -framework Foundation \
    "$ROOT/tools/macos/metal-probe.m" -o "$ROOT/target/macos/metal-probe"
"$ROOT/target/macos/metal-probe"
"$WINE" --version
echo "D3DMetal $metal_version from $WINE_LIB"
x86_64-w64-mingw32-gcc -Wall -O2 "$ROOT/tools/macos/probe.c" -o "$ROOT/target/macos/probe.exe" -ld3d12 -ldxgi
vodka_exec_wine "$ROOT/target/macos/probe.exe"
