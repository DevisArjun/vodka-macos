#!/bin/sh
set -eu
root="$(cd "$(dirname "$0")" && pwd -P)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:$PATH"
if [ "$(uname -s)" != Darwin ] || [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" != 1 ]; then
    echo "This launcher requires an Apple silicon Mac." >&2
    exit 1
fi
if [ "${1:-}" = --compare-runtime ]; then
    shift
    exec /usr/bin/python3 -B "$root/tools/macos/translator.py" "$@"
fi
if ! xcode-select -p >/dev/null 2>&1 || ! xcrun --find clang >/dev/null 2>&1; then
    echo "Install Apple's Command Line Tools with xcode-select --install and run this again." >&2
    if [ "${1:-}" != --check ] && [ -t 0 ]; then
        printf 'Open the Apple installer now? [y/N] '
        read -r ok
        case "$ok" in y|Y|yes) xcode-select --install ;; esac
    fi
    exit 1
fi
exec /usr/bin/python3 "$root/tools/macos/setup.py" "$@"
