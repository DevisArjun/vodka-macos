#!/usr/bin/env python3
"""Measure GPU occupancy between temporal upscaler passes in a Metal System Trace."""
import argparse
import collections
import re
import statistics
import xml.etree.ElementTree as ET

LABELS = {"process", "formatted-label", "gpu-state"}
TIMES = {"duration", "start-time"}


def intervals(source, pid):
    """Read an xctrace metal-gpu-intervals export. IDs can refer to nested elements."""
    refs = {}
    process = f"({pid})"
    for _, element in ET.iterparse(source):
        if "id" in element.attrib:
            if element.tag in LABELS:
                refs[element.get("id")] = element.get("fmt", "")
            elif element.tag in TIMES:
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
        match = re.search(r":(Render|Compute|Blit) Command \d+", label)
        kind = match[1] if match else "Other"
        if ":MetalFX_Temporal_" in label:
            kind = "MetalFX"
        yield start, end, kind, ":MetalFX_Temporal_BBR_PreProcessing" in label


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
    args = parser.parse_args()
    rows = list(cycles(intervals(args.xml, args.pid)))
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


if __name__ == "__main__":
    main()
