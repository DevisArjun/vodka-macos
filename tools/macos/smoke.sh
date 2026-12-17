#!/bin/sh
# Stand-in exercises write-watched memory and console instructions.
set -eu
. "$(dirname "$0")/env.sh"
cd "$ROOT"
vodka_toolchain
cargo build --locked --release --manifest-path tests/fixtures/stand-in/Cargo.toml \
    --target-dir target/fixtures --target "$TARGET"
export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
export LARP_MACOS_HOME="$LARP_MACOS_HOME/smoke"
export LARP_UPSCALER=off D3DM_ENABLE_METALFX=0 VODKA_TEST_STAND_IN=1
mkdir -p "$ROOT/target/macos"
title="$ROOT/target/fixtures/$TARGET/release/stand-in.exe"
if [ "${VODKA_SKIP_BUILD:-0}" != 1 ]; then "$ROOT/tools/macos/build.sh"; fi
export VODKA_SKIP_BUILD=1
log="$ROOT/target/macos/stand-in.log"
"$ROOT/tools/macos/vodka.sh" run "$title" --execute --console series-s >"$log" 2>&1 || {
    tail -35 "$log" >&2
    exit 1
}
grep -E 'stand-in title|code replaced for Rosetta' "$log"
grep -q '^stand-in title: ok' "$log"
