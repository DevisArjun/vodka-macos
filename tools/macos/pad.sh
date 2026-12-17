#!/bin/sh
# Sourced after env.sh. Launch immediately before exec so the helper
# observes the lifetime of this launch, including a Wine crash.
vodka_pad_tool() {
    pad_tool="$ROOT/target/macos/switch-pad"
    src="$ROOT/tools/macos/switch-pad.m"
    if [ ! -x "$pad_tool" ] || [ "$src" -nt "$pad_tool" ]; then
        mkdir -p "$ROOT/target/macos"
        /usr/bin/clang -O2 -Wall -fobjc-arc -framework GameController -framework Foundation \
            "$src" -o "$pad_tool" || return 1
    fi
}
vodka_start_pad() {
    if [ "${VODKA_SWITCH_PAD:-1}" = 0 ]; then
        echo 'Apple controller bridge disabled (VODKA_SWITCH_PAD=0). Using Wine input.' >&2
        return 0
    fi
    vodka_pad_tool || return 1
    pad_file="$(mktemp "$LARP_MACOS_HOME/switch-pad.XXXXXXXX")" || return 1
    export VODKA_SWITCH_PAD_FILE="$(windows "$pad_file")"
    "$pad_tool" "$pad_file" </dev/null &
}
