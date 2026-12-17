#!/bin/sh
set -eu
. "$(dirname "$0")/env.sh"
vodka_toolchain
cd "$ROOT"
profile="${VODKA_PROFILE:-release}"
# Cargo profiles select code generation. The diagnostic counters also
# require the matching feature, in their own output directory.
set -- --locked --profile "$profile" --target "$TARGET" -p larp --bin vodka
if [ "$profile" = diag ]; then
    set -- "$@" --features diagnostics
fi
cargo build "$@"
