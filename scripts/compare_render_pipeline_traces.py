#!/usr/bin/env python3
"""Compare Windows Glow API creation counts and separate PresentMon v1 captures."""
import argparse
import csv
import json
import math
import re
import statistics
from collections import Counter
from pathlib import Path


CREATION = (
    "glCreateShader", "glCompileShader", "glCreateProgram", "glLinkProgram",
    "glCreateShaderProgramv", "glGenProgramPipelines", "glCreateProgramPipelines",
    "glProgramBinary", "glShaderBinary",
)
SWAPS = {"SwapBuffers", "wglSwapBuffers", "wglSwapLayerBuffers"}
CALL = re.compile(r"^\s*(\d+)\s+(\w+)\(([^\n]*)")
MATCH_FIELDS = ("scenario", "adapter", "driver", "resolution", "settings", "frames",
                "trace_warmup", "present_warmup", "capture_protocol")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def trace_counts(lines, warmup, frames):
    require(warmup >= 1 and frames >= 1, "positive warmup and frames required")
    cold, measured = Counter(), Counter()
    swaps, previous, target = 0, -1, None
    for line in lines:
        match = CALL.match(line)
        if not match:
            continue
        number, name, args = match.groups()
        number = int(number)
        require(number > previous, "non-monotonic trace calls; use full plain dump")
        previous = number
        if name in CREATION:
            if swaps == 0:
                cold[name] += 1
            if warmup <= swaps < warmup + frames:
                measured[name] += 1
        if name in SWAPS:
            current = (name, args.split(",", 1)[0].split(")", 1)[0].strip())
            require(target is None or current == target, "multiple WGL swap targets")
            target = current
            swaps += 1
            if swaps == warmup + frames:
                break
    require(swaps == warmup + frames, "incomplete trace window")
    require(cold["glCreateShader"] > 0 and cold["glLinkProgram"] > 0,
            "no startup shader/link evidence; capture from process launch")
    return {"startup_before_first_swap": {k: cold[k] for k in CREATION},
            "measured": {k: measured[k] for k in CREATION}}


def present_intervals(rows, warmup, frames):
    require(warmup >= 1 and frames >= 1, "positive warmup and frames required")
    target, values = None, []
    for index, row in enumerate(rows):
        current = tuple((row.get(k) or "").strip()
                        for k in ("Application", "ProcessID", "SwapChainAddress"))
        require(all(current), "missing PresentMon process/swapchain identity")
        require(target is None or current == target, "multiple PresentMon processes/swapchains")
        target = current
        if index >= warmup:
            value = float(row["MsBetweenPresents"])
            require(math.isfinite(value) and value > 0, "invalid present interval")
            values.append(value)
        if len(values) == frames:
            break
    require(len(values) == frames, "incomplete PresentMon window")
    ordered = sorted(values)
    return {"samples": len(values), "p50_ms": statistics.median(values),
            "p95_ms": ordered[math.ceil(0.95 * len(values)) - 1],
            "max_ms": max(values), "over_16_67_ms": sum(v > 1000 / 60 for v in values),
            "over_33_33_ms": sum(v > 1000 / 30 for v in values)}


def read_capture(path):
    with path.open(encoding="utf-8") as f:
        meta = json.load(f)
    require(re.fullmatch(r"[0-9a-f]{40}", meta["sha"]) is not None, "full SHA required")
    require(meta["scenario"] in ("mode-switch", "shape-edit", "steady"), "unknown scenario")
    for key in ("adapter", "driver", "resolution", "settings", "capture_protocol"):
        require(isinstance(meta[key], str) and bool(meta[key].strip()), f"missing {key}")
    for key in ("frames", "trace_warmup", "present_warmup"):
        require(type(meta[key]) is int and 0 < meta[key] <= 1000000, f"invalid {key}")
    require(meta["frames"] >= 100, "at least 100 measured frames required")
    with (path.parent / meta["trace"]).open(encoding="utf-8-sig") as f:
        counts = trace_counts(f, meta["trace_warmup"], meta["frames"])
    with (path.parent / meta["present_csv"]).open(encoding="utf-8-sig", newline="") as f:
        intervals = present_intervals(csv.DictReader(f), meta["present_warmup"], meta["frames"])
    return meta, {"sha": meta["sha"], "gl_calls": counts, "present_intervals": intervals}


def compare(base, candidate):
    a, before = read_capture(base)
    b, after = read_capture(candidate)
    for key in MATCH_FIELDS:
        require(a[key] == b[key], f"mismatched capture field: {key}")
    return {"measurement": "GL API calls; separate CPU present intervals, not GPU execution time",
            "conditions": {key: a[key] for key in MATCH_FIELDS},
            "baseline": before, "candidate": after,
            "warm_gl_call_delta": {k: after["gl_calls"]["measured"][k] -
                                   before["gl_calls"]["measured"][k] for k in CREATION},
            "present_interval_delta_ms": {k: after["present_intervals"][k] -
                                          before["present_intervals"][k]
                                          for k in ("p50_ms", "p95_ms", "max_ms")}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(compare(args.baseline, args.candidate), indent=2, allow_nan=False))
    except (OSError, ValueError, KeyError, TypeError) as exc:
        parser.exit(2, f"capture rejected: {exc}\n")


if __name__ == "__main__":
    main()
