"""Summarize local synthetic trials. Reject additional fields and never echo input."""
import csv
import math
import statistics
import sys
from collections import defaultdict

FIELDS = "platform hardware task latency_ms missed idle_cpu_pct rss_mib".split()
PLATFORMS = ("windows", "macos", "x11", "wayland", "android")
TASKS = ("capture", "paste", "reconnect", "wake")


def summarize(stream):
    reader = csv.DictReader(stream)
    if reader.fieldnames != FIELDS:
        raise ValueError
    groups = defaultdict(list)
    for row in reader:
        if None in row or None in row.values():
            raise ValueError
        platform, hardware, task = (row[k] for k in FIELDS[:3])
        if platform not in PLATFORMS or task not in TASKS or hardware not in ("low", "mid", "high"):
            raise ValueError
        delay, missed, idle, rss = (float(row[k]) for k in FIELDS[3:])
        if not all(math.isfinite(x) and x >= 0 for x in (delay, idle, rss)) or missed not in (0, 1):
            raise ValueError
        groups[platform, hardware, task].append((delay, missed, idle, rss))
    for platform in PLATFORMS:
        for task in TASKS:
            keys = sorted(k for k in groups if k[0] == platform and k[2] == task)
            if not keys:
                yield [platform, "-", task, "untested", "", "", "", "", ""]
            for key in keys:
                rows = groups[key]
                times = sorted(t for t, missed, _, _ in rows if not missed)
                yield [*key, len(rows), len(rows) - len(times),
                       statistics.median(times) if times else "",
                       times[math.ceil(.95 * len(times)) - 1] if times else "",
                       statistics.median(r[2] for r in rows), max(r[3] for r in rows)]


if __name__ == "__main__":
    try:
        results = list(summarize(sys.stdin))
    except (csv.Error, ValueError, OverflowError):
        sys.exit("Expected the numeric trial format in docs/scorecard.md")
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow("platform hardware task trials missed median_ms p95_ms idle_cpu_pct peak_rss_mib".split())
    out.writerows(results)
