#!/usr/bin/env python3
"""Alternate exact base/head release binaries and preserve every sample."""
# SPDX-License-Identifier: MIT OR Apache-2.0
import argparse
import json
import math
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess


def sample(exe, n):
    result = subprocess.run([str(exe), str(n)], check=True, capture_output=True,
                            text=True, timeout=180)
    row = json.loads(result.stdout)
    assert row["points"] == n
    assert math.isfinite(row["elapsed_ms"]) and row["elapsed_ms"] > 0
    return row


def summarize(rows):
    values = sorted(row["elapsed_ms"] for row in rows)
    return {
        "p50_ms": statistics.median(values),
        "p95_ms": values[math.ceil(0.95 * len(values)) - 1],
        "max_allocation_calls": max(row["allocation_calls"] for row in rows),
        "max_peak_requested_live_bytes": max(
            row["peak_requested_live_bytes"] for row in rows),
        "max_process_peak_rss_bytes": max(
            (row["process_peak_rss_bytes"] for row in rows
             if row["process_peak_rss_bytes"] is not None), default=None),
    }


def cpu_description():
    if Path("/proc/cpuinfo").exists():
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    return os.environ.get("PROCESSOR_IDENTIFIER", platform.processor())


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--base-sha", required=True)
    parser.add_argument("--head-sha", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--trials", type=int, default=21)
    args = parser.parse_args()
    if args.trials < 20:
        parser.error("at least 20 trials for p95")
    paths = {"base": args.base.resolve(), "candidate": args.candidate.resolve()}
    report = {
        "base_sha": args.base_sha, "head_sha": args.head_sha,
        "os": platform.platform(), "arch": platform.machine(),
        "cpu": cpu_description(), "logical_cpus": os.cpu_count(),
        "rustc": subprocess.check_output(["rustc", "-Vv"], text=True),
        "trials": args.trials, "sizes": {}, "failure": None,
        "cache_counters": {"status": "not available"},
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)

    def save():
        args.output.write_text(json.dumps(report, indent=2), encoding="utf-8")

    try:
        for n in (10_000, 100_000, 1_000_000):
            entry = {"base": [], "candidate": [], "summary": {}}
            report["sizes"][str(n)] = entry
            warm = {key: sample(path, n) for key, path in paths.items()}
            assert warm["base"]["checksum"] == warm["candidate"]["checksum"]
            expected = warm["base"]["checksum"]
            for trial in range(args.trials):
                order = ("base", "candidate") if trial % 2 == 0 else ("candidate", "base")
                for key in order:
                    row = sample(paths[key], n)
                    assert row["checksum"] == expected, (key, n, trial, row)
                    entry[key].append(row)
            entry["summary"] = {key: summarize(entry[key]) for key in paths}
            entry["summary"]["p50_base_over_candidate"] = (
                entry["summary"]["base"]["p50_ms"] /
                entry["summary"]["candidate"]["p50_ms"])
            save()
            print(n, json.dumps(entry["summary"]), flush=True)
        if shutil.which("perf"):
            for key, path in paths.items():
                probe = subprocess.run(
                    ["perf", "stat", "-e", "cache-references,cache-misses",
                     "--", str(path), "1000000"],
                    capture_output=True, text=True, timeout=180)
                report["cache_counters"][key] = {
                    "exit_code": probe.returncode, "stderr": probe.stderr,
                    "scope": "whole process, includes reference and allocation pass",
                }
            report["cache_counters"]["status"] = "attempted; see exit codes"
    except Exception as exc:
        report["failure"] = repr(exc)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
