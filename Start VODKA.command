#!/bin/sh
root="$(cd "$(dirname "$0")" && pwd -P)"
"$root/start-macos.sh" "$@" || {
    printf '\nVODKA stopped. Press Return to close this window. '
    read -r answer
    exit 1
}
