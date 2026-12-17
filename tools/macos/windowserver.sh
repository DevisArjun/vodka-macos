#!/bin/sh
# Read-only sampler. Run in a separate Terminal before launching VODKA.
set -eu
export LC_ALL=C
case "${1:-}" in
    ""|--once) ;;
    *) echo "Usage: sh tools/macos/windowserver.sh [--once]" >&2; exit 2 ;;
esac

pid=$(pgrep -x WindowServer | head -1)
if [ -z "$pid" ]; then
    echo "WindowServer is unavailable. Run this in a macOS desktop session." >&2
    exit 1
fi

sample() {
    # Keep top's units. MEM and CMPRS overlap and must not be added to RSS.
    stats=$(top -l 1 -pid "$pid" -stats pid,mem,cmprs,ports |
        awk -v pid="$pid" '$1 == pid && NF == 4 { print $1 "," $2 "," $3 "," $4 }')
    if [ -z "$stats" ]; then
        echo "Lost WindowServer PID $pid. Start a new sample series." >&2
        exit 1
    fi
    rss=$(ps -p "$pid" -o rss= | awk '{print $1}')
    swap=$(sysctl -n vm.swapusage | awk '{for (i=1;i<=NF;i++) if ($i=="used") print $(i+2)}')
    printf '%s,%s,%s,%s,%s\n' "$(date -u +%FT%TZ)" "$1" "$stats" "$rss" "$swap"
}

running() {
    pgrep -x 'vodka[.]exe' >/dev/null
}

echo 'utc,phase,windowserver_pid,ws_mem,ws_compressed,ws_ports,ws_rss_kib,system_swap_used'
if running; then
    sample running
else
    sample before
    if [ "${1:-}" != --once ]; then
        echo "Waiting for vodka.exe. Start the game normally in another window." >&2
        until running; do sleep 2; done
        sample running
    fi
fi
if [ "${1:-}" = --once ]; then exit 0; fi

# Poll for exit every five seconds, sample the heavier counters every 30.
ticks=0
while running; do
    sleep 5
    ticks=$((ticks + 1))
    if [ "$ticks" -eq 6 ] && running; then
        sample running
        ticks=0
    fi
done
echo "VODKA closed. Collecting five minutes of post-exit data." >&2
sample exited
for minute in 1 2 3 4 5; do
    sleep 60
    if running; then
        echo "Another VODKA run started. Ending this sample series." >&2
        exit 0
    fi
    sample "after_${minute}m"
done
