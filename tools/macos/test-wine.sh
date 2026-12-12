#!/bin/sh
# e.g. tools/macos/test-wine.sh -p larp-core -p larp-shader --lib
set -eu
. "$(dirname "$0")/env.sh"
cd "$ROOT"
vodka_toolchain
export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
mkdir -p "$(dirname "$WINEPREFIX")"
# Cargo splits runner strings on spaces, including those in a CrossOver path.
runner="$(mktemp /tmp/vodka-wine.XXXXXX)"
trap 'rm -f "$runner"' EXIT
cat > "$runner" <<'RUNNER'
#!/bin/sh
exec "$WINE" "$@"
RUNNER
chmod +x "$runner"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUNNER="$runner"
cargo test --locked --target "$TARGET" "$@"
