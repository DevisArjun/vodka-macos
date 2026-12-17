#!/usr/bin/env python3
"""Measure GPU occupancy between temporal upscaler passes in a Metal System Trace."""
import argparse
import bisect
import collections
import re
import statistics
import xml.etree.ElementTree as ET

LABELS = {"process", "formatted-label", "gpu-state"}
TIMES = {"duration", "start-time"}


def intervals(source, pid, commands=None):
    """Read an xctrace metal-gpu-intervals export. IDs can refer to nested elements."""
    refs = {}
    process = f"({pid})"
    for _, element in ET.iterparse(source):
        if "id" in element.attrib:
            if element.tag in LABELS:
                refs[element.get("id")] = element.get("fmt", "")
            elif element.tag in TIMES or (commands is not None and element.tag == "metal-command-buffer-id"):
                refs[element.get("id")] = element.text
        if element.tag != "row":
            continue
        fields = {}
        for child in element:
            # The first duration is execution time. Later durations may
            # describe queue delay. Only the first label names the encoder.
            key = child.get("ref", child.get("id"))
            if key in refs:
                fields.setdefault(child.tag, refs[key])
        element.clear()
        if not fields.get("process", "").endswith(process) or fields.get("gpu-state") != "Active":
            continue
        start = int(fields["start-time"])
        end = start + int(fields["duration"])
        label = fields.get("formatted-label", "")
        match = re.search(r":(Render|Compute|Blit) Command (\d+)", label)
        kind = match[1] if match else "Other"
        if ":MetalFX_Temporal_" in label:
            kind = "MetalFX"
        buffer = fields.get("metal-command-buffer-id")
        if commands is not None and match and buffer and end > start:
            # One command may execute on multiple channels, or resume later.
            key = (buffer, int(match[2]))
            previous, earliest = commands.get(key, (kind, start))
            commands[key] = (kind if previous == kind else "Unknown", min(start, earliest))
        yield start, end, kind, ":MetalFX_Temporal_BBR_PreProcessing" in label


def blit_counts(commands, anchors):
    """Count isolated blits by encoded order within a buffer, never by GPU start order."""
    boundaries = sorted(set(anchors))
    rows = [collections.Counter() for _ in boundaries[1:]]
    for (buffer, index), (kind, start) in commands.items():
        if kind != "Blit":
            continue
        slot = bisect.bisect_right(boundaries, start) - 1
        if not 0 <= slot < len(rows):
            continue
        row = rows[slot]
        row["Blit commands"] += 1
        before = commands.get((buffer, index - 1), (None,))[0]
        after = commands.get((buffer, index + 1), (None,))[0]
        work = ("Compute", "Render")
        if before in work and after in work:
            row["Between passes"] += 1
            if before == after == "Compute":
                row["Between compute"] += 1
    return rows


def cycles(events):
    """Sweep endpoints so overlapping work and intervals spanning boundaries count once."""
    points = []
    boundaries = set()
    for start, end, kind, first in events:
        if end <= start:
            continue
        points.extend(((start, kind, 1), (end, kind, -1)))
        if first:
            boundaries.add(start)
    active = collections.Counter()
    times = collections.Counter()
    last = origin = None
    for stamp, kind, delta in sorted(points):
        if origin is not None and stamp > last:
            elapsed = stamp - last
            times["Total"] += elapsed
            if active:
                times["GPU active"] += elapsed
                for name in active:
                    times[name] += elapsed
                if len(active) == 1:
                    times[next(iter(active)) + " alone"] += elapsed
            else:
                times["No game GPU work"] += elapsed
        if stamp in boundaries and stamp != origin:
            if origin is not None:
                yield times
            times = collections.Counter()
            origin = stamp
        active[kind] += delta
        if not active[kind]:
            del active[kind]
        last = stamp


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("xml", help="xctrace export of the metal-gpu-intervals table")
    parser.add_argument("--pid", type=int, required=True, help="game process ID from the recording")
    parser.add_argument("--blits", action="store_true", help="count blit commands between GPU passes")
    args = parser.parse_args()
    commands = {} if args.blits else None
    events = intervals(args.xml, args.pid, commands)
    if args.blits:
        events = list(events)
    rows = list(cycles(events))
    if len(rows) < 2:
        parser.error("Need at least three MetalFX temporal preprocessing passes for this PID")
    long = sum(row["Total"] > 100_000_000 for row in rows)
    print(f"{len(rows)} complete MetalFX intervals, {long} over 100 ms included")
    print("Time in ms            Mean   Median      P95")
    for key in ("Total", "GPU active", "No game GPU work", "Compute", "Render", "Blit", "MetalFX", "Other"):
        if not any(row[key] for row in rows):
            continue
        for name in (key, key + " alone"):
            if name != key and not any(row[name] for row in rows):
                continue
            values = [row[name] / 1e6 for row in rows]
            p95 = statistics.quantiles(values, n=20, method="inclusive")[18]
            print(f"{name:18} {statistics.mean(values):7.3f} {statistics.median(values):8.3f} {p95:8.3f}")

    if args.blits:
        if not commands:
            parser.error("No numbered commands with Metal command buffer IDs for this PID")
        counts = blit_counts(commands, (a for a, b, _, first in events if first and b > a))
        print("Commands/interval    Mean   Median      P95")
        for key in ("Blit commands", "Between passes", "Between compute"):
            values = [row[key] for row in counts]
            p95 = statistics.quantiles(values, n=20, method="inclusive")[18]
            print(f"{key:18} {statistics.mean(values):7.1f} {statistics.median(values):8.1f} {p95:8.1f}")


if __name__ == "__main__":
    main()
