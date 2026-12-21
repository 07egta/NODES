"""Run identical release executables in alternating AB/BA order, preserving raw receipts."""
import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import time


def invoke(executable, workload):
    if os.name != "nt":
        with tempfile.TemporaryDirectory() as tmp:
            rss_file = Path(tmp) / "rss.txt"
            proc = subprocess.run(
                ["/usr/bin/time", "-f", "%M", "-o", str(rss_file), str(executable), workload],
                check=True, capture_output=True, text=True, timeout=120,
            )
            result = json.loads(proc.stdout)
            result["process_peak_rss_bytes"] = int(rss_file.read_text().strip()) * 1024
            return result

    # GetProcessMemoryInfo reports the process's peak working set. The process
    # handle remains owned by Popen; polling never injects code into the child.
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
            *[(name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage",
                "QuotaNonPagedPoolUsage", "PagefileUsage", "PeakPagefileUsage",
            )],
        ]

    get_info = ctypes.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo
    get_info.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    get_info.restype = wintypes.BOOL
    with subprocess.Popen(
        [str(executable), workload], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    ) as proc:
        peak = 0
        deadline = time.monotonic() + 120
        while True:
            counters = Counters()
            counters.cb = ctypes.sizeof(counters)
            if get_info(int(proc._handle), ctypes.byref(counters), counters.cb):
                peak = max(peak, counters.PeakWorkingSetSize)
            if proc.poll() is not None:
                break
            if time.monotonic() > deadline:
                proc.kill()
                proc.communicate()
                raise TimeoutError(workload)
            time.sleep(0.001)
        stdout, stderr = proc.communicate()
        if proc.returncode:
            raise RuntimeError(f"{workload}: {stderr}")
        result = json.loads(stdout)
        result["process_peak_rss_bytes"] = peak or None
        return result


def summary(rows, field):
    values = sorted(row[field] for row in rows if row[field] is not None)
    if not values:
        return None
    return {"p50": statistics.median(values), "p95": values[math.ceil(len(values) * .95) - 1]}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--base", required=True, type=Path)
    p.add_argument("--head", required=True, type=Path)
    p.add_argument("--base-sha", required=True)
    p.add_argument("--head-sha", required=True)
    p.add_argument("--source", required=True, type=Path)
    p.add_argument("--output", required=True, type=Path)
    a = p.parse_args()
    paths = {"base": a.base.resolve(), "head": a.head.resolve()}
    report = {
        "base_sha": a.base_sha, "head_sha": a.head_sha,
        "source_sha256": hashlib.sha256(a.source.read_bytes()).hexdigest(),
        "host": platform.platform(), "processor": platform.processor(),
        "rustc": subprocess.check_output(["rustc", "-Vv"], text=True),
        "binary_sha256": {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in paths.items()},
        "pairs": 9, "warmup_pairs_excluded": 1, "results": {}, "failure": None,
    }
    try:
        for workload in ("dense", "sparse", "repeat", "polygon"):
            rows = {"base": [], "head": []}
            report["results"][workload] = {"raw": rows}
            for iteration in range(10):
                order = ("base", "head") if iteration % 2 == 0 else ("head", "base")
                for name in order:
                    row = invoke(paths[name], workload)
                    if row["workload"] != workload:
                        raise ValueError("unexpected workload")
                    if iteration:
                        rows[name].append(row)
            if {x["items"] for x in rows["base"] + rows["head"]} != {rows["base"][0]["items"]}:
                raise ValueError("fixture size differs")
            report["results"][workload]["summary"] = {
                name: {field: summary(entries, field) for field in (
                    "elapsed_ns", "alloc_realloc_calls", "peak_requested_heap_bytes",
                    "initial_requested_heap_bytes", "final_requested_heap_bytes", "process_peak_rss_bytes",
                )} for name, entries in rows.items()
            }
    except Exception as exc:
        report["failure"] = repr(exc)
        raise
    finally:
        a.output.write_text(json.dumps(report, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
