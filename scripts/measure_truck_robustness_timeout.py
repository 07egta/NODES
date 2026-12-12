#!/usr/bin/env python3
"""Run one compiled libtest fixture per process with a hard timeout.

Pass the *test binary*, not cargo: killing the test process also stops its Rayon
threads. Time includes process startup; Linux peak RSS is /proc VmHWM observed
during polling (may miss very short processes); other platforms report null.
No failure/timeout counts as a passing sample.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import time


def high_water(pid):
    if not Path("/proc").is_dir():
        return None
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1]) * 1024
    except (OSError, ValueError, IndexError):
        pass
    return None


def run(binary, name, timeout, log):
    start = time.monotonic()
    peak = None
    with log.open("wb") as output:
        process = subprocess.Popen(
            [str(binary), name, "--exact", "--nocapture", "--test-threads=1"],
            stdout=output, stderr=subprocess.STDOUT,
        )
        expired = False
        try:
            while True:
                rss = high_water(process.pid)
                if rss is not None:
                    peak = max(peak or 0, rss)
                if process.poll() is not None:
                    break
                if time.monotonic() - start >= timeout:
                    expired = True
                    process.kill()
                    break
                time.sleep(0.02)
        finally:
            if process.poll() is None:
                process.kill()
            process.wait()
    elapsed = time.monotonic() - start
    # libtest returns success when a filter selects zero tests; don't accept that.
    output = log.read_text(errors="replace")
    ran_one = "running 1 test" in output and "1 passed;" in output
    return {
        "elapsed_s": elapsed, "peak_rss_observed_bytes": peak,
        "returncode": process.returncode, "timeout": expired,
        "passed": not expired and process.returncode == 0 and ran_one,
        "log": str(log),
    }


def percentile(values, p):
    return sorted(values)[max(0, math.ceil(len(values) * p) - 1)] if values else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--sha", required=True, help="source SHA supplied by the caller")
    parser.add_argument("--test", default="random_in_range_mixes_never_panic")
    parser.add_argument("--timeout", type=float, default=600)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if not math.isfinite(args.timeout) or args.timeout <= 0 or args.repeats < 1:
        parser.error("positive finite timeout and positive repeats required")
    binary = args.binary.resolve(strict=True)
    args.output.mkdir(parents=True, exist_ok=False)
    with binary.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    samples = [
        run(binary, args.test, args.timeout, args.output / f"run-{i + 1}.log")
        for i in range(args.repeats)
    ]
    valid = [s["elapsed_s"] for s in samples if s["passed"]]
    report = {
        "source_sha_declared": args.sha, "binary_sha256": digest, "test": args.test,
        "platform": os.name, "timeout_s": args.timeout, "samples": samples,
        "successful_samples": len(valid), "p50_s": percentile(valid, 0.5),
        "p95_s": percentile(valid, 0.95),
    }
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    return 0 if len(valid) == args.repeats else 1


if __name__ == "__main__":
    raise SystemExit(main())
