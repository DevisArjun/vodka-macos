#!/usr/bin/env python3
"""Measure a manually identified gameplay interval of a VODKA macOS log."""
import argparse
import datetime as dt
import math
import re
import statistics
from pathlib import Path


def samples(lines, start):
    for line in lines:
        if "macOS frame rates " not in line:
            continue
        fields = dict(re.findall(r"(\w+)=([\d.]+)", line))
        if not {"frames", "seconds", "real", "generated", "dxr_builds_recorded"} <= fields.keys():
            continue  # Interrupted write at the end of a log.
        end = dt.datetime.fromisoformat(line.split()[0].replace("Z", "+00:00"))
        seconds = float(fields["seconds"])
        if seconds <= 0 or not math.isfinite(seconds):
            continue
        if end - dt.timedelta(seconds=seconds) < start:
            continue
        yield end, seconds, [int(fields[key]) for key in ("frames", "real", "generated", "dxr_builds_recorded")]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--start", required=True, help="UTC time in gameplay, e.g. 2026-12-12T21:10:00Z")
    parser.add_argument("--seconds", type=float, default=60)
    args = parser.parse_args()
    start = dt.datetime.fromisoformat(args.start.replace("Z", "+00:00"))
    if start.tzinfo is None or not math.isfinite(args.seconds) or args.seconds <= 0:
        parser.error("Supply an explicit time zone and a positive duration")
    duration = 0
    rates = []
    totals = [0] * 4
    previous = None
    with args.log.open(errors="replace") as log:
        for end, seconds, counts in samples(log, start):
            if previous and abs((end - previous).total_seconds() - seconds) > 0.25:
                parser.error("Noncontiguous samples. Select an uninterrupted run")
            previous = end
            duration += seconds
            totals = [a + b for a, b in zip(totals, counts)]
            rates.append(counts[0] / seconds)
            if duration >= args.seconds:
                break
    if duration < args.seconds:
        parser.error(f"Only {duration:.1f}s of complete samples after the selected start")
    frames, real, generated, dxr = totals
    print(f"{duration:.2f}s, {frames} game frames, {real} real and {generated} generated successful presents")
    print(f"Render {frames / duration:.2f} FPS, generated {generated / duration:.2f} FPS, "
          f"total presents {(real + generated) / duration:.2f} FPS")
    print(f"Render FPS per interval, minimum {min(rates):.2f}, median {statistics.median(rates):.2f}")
    print(f"DXR builds recorded {dxr}")
    if not dxr:
        print("No DXR builds in this interval. Check scene selection and RT configuration.")


if __name__ == "__main__":
    main()
