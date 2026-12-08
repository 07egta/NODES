#!/usr/bin/env python3
"""Pair #1792 GL audit JSON receipts with separate, untraced PresentMon v1 captures."""
import argparse
import csv
import json
import math
import re
import statistics
from pathlib import Path


# Receipt schema from audit_gl_pipeline_reuse.py at d1173be94fd519f62b42ce1ce46c4cc159a0fdd1.
GROUPS = ("shader_create_calls", "shader_compile_calls", "program_create_calls",
          "program_link_calls", "combined_shader_program_calls", "program_pipeline_object_calls",
          "program_binary_calls", "context_create_calls")
MATCH_FIELDS = ("scenario", "adapter", "driver", "resolution", "settings", "application",
                "frames", "trace_warmup", "present_warmup", "capture_protocol")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def valid_count(value):
    return type(value) is int and value >= 0


def receipt_counts(receipt, meta):
    require(receipt["declared_build_sha"] == meta["sha"], "GL receipt SHA mismatch")
    require(receipt["scenario"] == meta["scenario"], "GL receipt scenario mismatch")
    require(receipt["external_frame_timing"] is None, "use untimed GL receipts; timing is separate")
    frames = receipt["per_frame"]
    require(receipt["frames"] == meta["frames"] == len(frames), "GL frame count mismatch")
    start, end = receipt["start_swap"], receipt["end_swap"]
    require(valid_count(start) and valid_count(end) and start < end, "invalid GL swap bounds")
    previous = start
    totals = dict.fromkeys(GROUPS, 0)
    for frame in frames:
        call = frame["end_call"]
        require(valid_count(call) and previous < call <= end, "invalid GL frame order")
        previous = call
        for key in GROUPS:
            require(valid_count(frame[key]), "invalid GL call count")
            totals[key] += frame[key]
    require(previous == end and set(receipt["totals"]) == set(GROUPS), "GL receipt schema mismatch")
    require(all(valid_count(receipt["totals"][k]) for k in GROUPS) and receipt["totals"] == totals,
            "GL receipt totals mismatch")
    require(totals["context_create_calls"] == 0, "context recreated in warm window; investigate separately")
    return {"frames": len(frames), "start_swap": start, "end_swap": end, "totals": totals}


def present_intervals(rows, warmup, frames, application):
    require(warmup >= 1 and frames >= 1, "positive warmup and frames required")
    target, values = None, []
    for index, row in enumerate(rows):
        current = tuple((row.get(k) or "").strip()
                        for k in ("Application", "ProcessID", "SwapChainAddress"))
        require(all(current), "missing PresentMon process/swapchain identity")
        require(current[0].casefold() == application.casefold(), "wrong PresentMon application")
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
    with path.open(encoding="utf-8-sig") as f:
        meta = json.load(f)
    require(re.fullmatch(r"[0-9a-f]{40}", meta["sha"]) is not None, "full SHA required")
    require(meta["scenario"] in ("mode-switch", "shape-edit", "steady"), "unknown scenario")
    for key in ("adapter", "driver", "resolution", "settings", "application", "capture_protocol"):
        require(isinstance(meta[key], str) and bool(meta[key].strip()), f"missing {key}")
    for key in ("frames", "trace_warmup", "present_warmup"):
        require(type(meta[key]) is int and 0 < meta[key] <= 1000000, f"invalid {key}")
    require(100 <= meta["frames"] <= 10000, "100 to 10000 measured frames required")
    with (path.parent / meta["gl_receipt"]).open(encoding="utf-8-sig") as f:
        counts = receipt_counts(json.load(f), meta)
    with (path.parent / meta["present_csv"]).open(encoding="utf-8-sig", newline="") as f:
        intervals = present_intervals(csv.DictReader(f), meta["present_warmup"],
                                      meta["frames"], meta["application"])
    return meta, {"sha": meta["sha"], "gl_receipt": counts, "present_intervals": intervals}


def compare(base, candidate):
    a, before = read_capture(base)
    b, after = read_capture(candidate)
    for key in MATCH_FIELDS:
        require(a[key] == b[key], f"mismatched capture field: {key}")
    return {"measurement": "GL API counts and separate CPU present intervals, not GPU execution time",
            "conditions": {key: a[key] for key in MATCH_FIELDS},
            "baseline": before, "candidate": after,
            "warm_gl_call_delta": {k: after["gl_receipt"]["totals"][k] -
                                   before["gl_receipt"]["totals"][k] for k in GROUPS},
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
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        parser.exit(2, f"capture rejected: {exc}\n")


if __name__ == "__main__":
    main()
