#!/bin/sh
set -eu
. "$(dirname "$0")/env.sh"
vodka_toolchain
cd "$ROOT"
cargo build --locked --profile "${VODKA_PROFILE:-release}" --target "$TARGET" -p larp --bin vodka
