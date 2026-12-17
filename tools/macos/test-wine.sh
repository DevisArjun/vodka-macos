#!/bin/sh
# e.g. tools/macos/test-wine.sh -p larp-core -p larp-shader --lib
set -eu
. "$(dirname "$0")/env.sh"
cd "$ROOT"
vodka_toolchain
if [ "${VODKA_CROSSARCH:-0}" = 1 ]; then
    export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-crossarch-test}"
else
    export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
fi
mkdir -p "$(dirname "$WINEPREFIX")"
# Cargo splits runner strings on spaces, including those in a CrossOver path.
stage="$(mktemp -d /tmp/vodka-wine.XXXXXX)"
runner="$stage/run"
trap 'rm -f "$runner" "$stage/d3dcompiler_47.dll" "$stage/test.exe"; rmdir "$stage"' EXIT
# Native FXC resolves beside the executable. Keep both files out of the
# shared Cargo output directory and use the launcher's verified compiler.
if [ "${VODKA_TEST_FXC:-0}" = 1 ]; then
    fxc="$(cd tools/macos && /usr/bin/python3 -B -c 'import setup; print(setup.compiler(True))')"
    cp "$fxc" "$stage/d3dcompiler_47.dll"
    export WINEDLLOVERRIDES="d3dcompiler_47=n,b;$WINEDLLOVERRIDES"
fi
cat > "$runner" <<'RUNNER'
#!/bin/sh
set -eu
stage="$(dirname "$0")"
if [ -f "$stage/d3dcompiler_47.dll" ]; then
    cp "$1" "$stage/test.exe"
    shift
    set -- "$stage/test.exe" "$@"
fi
if [ -n "${WINE_WRAPPER:-}" ] && [ -f "$WINE_WRAPPER" ]; then
    exec "$WINE" "$WINE_WRAPPER" --run -- "$@"
else
    exec "$WINE" "$@"
fi
RUNNER
chmod +x "$runner"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUNNER="$runner"
cargo test --locked --target "$TARGET" "$@"
