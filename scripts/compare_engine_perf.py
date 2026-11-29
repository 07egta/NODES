#!/usr/bin/env python3
"""Compare existing evaluator timing tests on one machine, alternating run order."""
import argparse
import json
import math
import os
import platform
import re
import statistics
import subprocess
from pathlib import Path

SAMPLES = 7
RELATIVE = 0.25
ABS_MS = 0.5
PATTERNS = {
    "chain": (r"\bchain=2000\b", ("cold_ms", "warm_ms", "edit_last_ms", "edit_first_ms")),
    "flow100": (r"\bflow nodes=100\b", ("cold_ms", "warm_ms", "cutoff_ms", "tail_ms")),
    "flow1000": (r"\bflow nodes=1000\b", ("cold_ms", "warm_ms", "cutoff_ms", "tail_ms")),
    "flow10000": (r"\bflow nodes=10000\b", ("cold_ms", "warm_ms", "cutoff_ms", "tail_ms")),
    "wide": (r"\bwide=48\b", ("one_thread_ms", "eight_threads_ms")),
    "cancel": (r"\bcancel after 50 polls:", ("stop_ms",)),
}


def parse(text):
    result = {}
    for name, (prefix, keys) in PATTERNS.items():
        lines = [line for line in text.splitlines() if re.search(prefix, line)]
        if len(lines) != 1:
            raise ValueError(f"Expected one timing line for {name}, got {len(lines)}")
        for key in keys:
            matches = re.findall(rf"\b{key}=([^\s]+)", lines[0])
            if len(matches) != 1:
                raise ValueError(f"Missing or duplicated metric {name}.{key}")
            value = float(matches[0])
            if not math.isfinite(value) or value < 0:
                raise ValueError(f"Invalid timing {name}.{key}: {value}")
            result[f"{name}.{key}"] = value
    return result


def classify(base, candidate):
    if len(base) != SAMPLES or len(candidate) != SAMPLES:
        raise ValueError("Incomplete paired samples")
    b, c = statistics.median(base), statistics.median(candidate)
    exceeded = sum(y - x >= max(ABS_MS, RELATIVE * x) for x, y in zip(base, candidate))
    median_exceeded = c - b >= max(ABS_MS, RELATIVE * b)
    status = "regression" if median_exceeded and exceeded >= 5 else (
        "inconclusive" if median_exceeded or exceeded >= 5 else "pass"
    )
    return {"base_ms": base, "candidate_ms": candidate, "base_median_ms": b,
            "candidate_median_ms": c, "exceeding_pairs": exceeded, "status": status}


def command(args, cwd, timeout=1800):
    run = subprocess.run(args, cwd=cwd, text=True, encoding="utf-8", errors="replace",
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
    if run.returncode:
        raise RuntimeError(f"Command failed ({run.returncode}): {args}\n{run.stdout[-16000:]}")
    return run.stdout


def measure(directory):
    return parse(command(["cargo", "test", "--locked", "--test", "engine_perf_tests", "--",
                          "--nocapture", "--test-threads=1"], directory))


def compare(base, candidate, output):
    if base.resolve() == candidate.resolve():
        raise ValueError("Separate base and candidate checkouts required")
    if os.environ.get("CARGO_TARGET_DIR"):
        raise ValueError("Do not share CARGO_TARGET_DIR between the two checkouts")
    report = {"base_sha": command(["git", "rev-parse", "HEAD"], base).strip(),
              "candidate_sha": command(["git", "rev-parse", "HEAD"], candidate).strip(),
              "rustc": command(["rustc", "--version", "--verbose"], base).strip(),
              "platform": platform.platform(), "logical_cpus": os.cpu_count(),
              "profile": "cargo test (not release)", "relative_threshold": RELATIVE,
              "absolute_threshold_ms": ABS_MS, "samples": SAMPLES, "metrics": {}}
    if report["rustc"] != command(["rustc", "--version", "--verbose"], candidate).strip():
        raise ValueError("Compiler mismatch")
    # Build/warm up both outside measured samples. Each subsequent cargo invocation
    # starts a fresh test process; only timings inside the existing tests are parsed.
    measure(base)
    measure(candidate)
    a, b = [], []
    for i in range(SAMPLES):
        if i % 2:
            y, x = measure(candidate), measure(base)
        else:
            x, y = measure(base), measure(candidate)
        a.append(x)
        b.append(y)
        print(f"Completed paired sample {i + 1}/{SAMPLES}", flush=True)
    for key in a[0]:
        report["metrics"][key] = classify([x[key] for x in a], [x[key] for x in b])
    output.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8")
    for key, metric in report["metrics"].items():
        print(f"{key}: {metric['base_median_ms']:.3f} -> {metric['candidate_median_ms']:.3f} ms"
              f" ({metric['status']}, {metric['exceeding_pairs']}/{SAMPLES} pairs)")
    statuses = {metric["status"] for metric in report["metrics"].values()}
    return 1 if "regression" in statuses else 2 if "inconclusive" in statuses else 0


def self_test():
    fixture = "\n".join(prefix + " " + " ".join(f"{key}=1.25" for key in keys)
                        for prefix, keys in [("chain=2000", PATTERNS["chain"][1]),
                                             ("flow nodes=100", PATTERNS["flow100"][1]),
                                             ("flow nodes=1000", PATTERNS["flow1000"][1]),
                                             ("flow nodes=10000", PATTERNS["flow10000"][1]),
                                             ("wide=48", PATTERNS["wide"][1]),
                                             ("cancel after 50 polls:", PATTERNS["cancel"][1])])
    assert len(parse(fixture)) == 19
    for invalid in (fixture + "\n" + fixture, fixture.replace("1.25", "NaN"),
                    fixture.replace("1.25", "-1"), fixture.split("\n", 1)[1]):
        try:
            parse(invalid)
        except ValueError:
            continue
        raise AssertionError("Invalid fixture accepted")
    assert classify([10] * 7, [13] * 7)["status"] == "regression"
    assert classify([10] * 7, [11] * 7)["status"] == "pass"
    assert classify([0.1] * 7, [0.3] * 7)["status"] == "pass"
    assert classify([10] * 7, [13] * 4 + [10] * 3)["status"] == "inconclusive"
    print("Timing parser and paired regression classifier self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--base", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--output", type=Path, default=Path("engine-perf.json"))
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.base or not args.candidate:
        parser.error("--base and --candidate are required")
    return compare(args.base, args.candidate, args.output)


if __name__ == "__main__":
    raise SystemExit(main())
