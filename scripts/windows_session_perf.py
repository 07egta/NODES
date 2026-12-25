#!/usr/bin/env python3
"""Physical Windows desktop session telemetry. Standard library; no product changes."""
import argparse
import ctypes
import datetime as dt
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time

SCHEMA = 1
MIB = 1024 * 1024
SCALES = (100, 1000, 10000)
SCENARIOS = ("idle", "pan-zoom")
MIN_PAIRS = 5
FLOORS = {"cpu_mean_percent": 1.0, "cpu_p95_percent": 1.0,
          "peak_observed_mib": 32.0, "private_p95_mib": 32.0}


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def utc_now():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def write_json(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, allow_nan=False)
        stream.write("\n")


def read_json(path):
    with path.open(encoding="utf-8") as stream:
        return json.load(stream)


def p95(values):
    return sorted(values)[math.ceil(len(values) * 0.95) - 1]


def finite_nonnegative(value):
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and math.isfinite(value) and value >= 0)


def summarize(rows, logical_cpus, duration):
    if not isinstance(logical_cpus, int) or not 1 <= logical_cpus <= 4096:
        raise ValueError("invalid logical CPU count")
    if not isinstance(duration, int) or not 10 <= duration <= 120:
        raise ValueError("invalid session duration")
    if len(rows) < math.ceil(duration * 0.9) + 1:
        raise ValueError("incomplete samples")
    keys = ("seconds", "cpu_seconds", "working_bytes", "peak_bytes", "private_bytes")
    for row in rows:
        if not all(finite_nonnegative(row.get(key)) for key in keys):
            raise ValueError("nonfinite or negative sample")
        if row["peak_bytes"] < row["working_bytes"]:
            raise ValueError("invalid working set counter")
    if rows[0]["seconds"] != 0 or not duration - 0.25 <= rows[-1]["seconds"] <= duration + 1.5:
        raise ValueError("incomplete measurement interval")
    intervals = []
    for left, right in zip(rows, rows[1:]):
        wall = right["seconds"] - left["seconds"]
        cpu = right["cpu_seconds"] - left["cpu_seconds"]
        if not 0.25 <= wall <= 2.5 or cpu < 0 or right["peak_bytes"] < left["peak_bytes"]:
            raise ValueError("invalid sample order, gap or counter reset")
        percent = 100 * cpu / (wall * logical_cpus)
        if percent > 105:
            raise ValueError("CPU counter inconsistent with wall interval")
        intervals.append(percent)
    total = rows[-1]["seconds"] - rows[0]["seconds"]
    return {
        "cpu_mean_percent": 100 * (rows[-1]["cpu_seconds"] - rows[0]["cpu_seconds"]) /
        (total * logical_cpus),
        "cpu_p95_percent": p95(intervals),
        "working_p95_mib": p95([r["working_bytes"] / MIB for r in rows]),
        "peak_observed_mib": max(r["peak_bytes"] for r in rows) / MIB,
        "private_p95_mib": p95([r["private_bytes"] / MIB for r in rows]),
    }


class WindowsCounters:
    """Process-only counters; peak working set is lifetime high-water observed live."""

    def __init__(self, pid):
        from ctypes import wintypes as w

        class Memory(ctypes.Structure):
            _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [
                (name, ctypes.c_size_t) for name in (
                    "peak", "working", "quota_peak_paged", "quota_paged",
                    "quota_peak_nonpaged", "quota_nonpaged", "pagefile",
                    "peak_pagefile", "private")]

        self.memory_type = Memory
        self.filetime = w.FILETIME
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.psapi = ctypes.WinDLL("psapi", use_last_error=True)
        self.kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
        self.kernel.OpenProcess.restype = w.HANDLE
        self.kernel.CloseHandle.argtypes = [w.HANDLE]
        self.kernel.CloseHandle.restype = w.BOOL
        self.kernel.GetProcessTimes.argtypes = [w.HANDLE] + [ctypes.POINTER(w.FILETIME)] * 4
        self.kernel.GetProcessTimes.restype = w.BOOL
        self.psapi.GetProcessMemoryInfo.argtypes = [w.HANDLE, ctypes.POINTER(Memory), w.DWORD]
        self.psapi.GetProcessMemoryInfo.restype = w.BOOL
        # PROCESS_QUERY_INFORMATION | PROCESS_VM_READ
        self.handle = self.kernel.OpenProcess(0x0400 | 0x0010, False, pid)
        if not self.handle:
            raise ctypes.WinError(ctypes.get_last_error())

    def close(self):
        self.kernel.CloseHandle(self.handle)

    def read(self):
        created, exited, kernel, user = (self.filetime() for _ in range(4))
        if not self.kernel.GetProcessTimes(self.handle, *(
            ctypes.byref(t) for t in (created, exited, kernel, user)
        )):
            raise ctypes.WinError(ctypes.get_last_error())
        memory = self.memory_type()
        memory.cb = ctypes.sizeof(memory)
        if not self.psapi.GetProcessMemoryInfo(self.handle, ctypes.byref(memory), memory.cb):
            raise ctypes.WinError(ctypes.get_last_error())

        def ticks(t):
            return (t.dwHighDateTime << 32) | t.dwLowDateTime

        return {"cpu_seconds": (ticks(kernel) + ticks(user)) / 10_000_000,
                "working_bytes": memory.working, "peak_bytes": memory.peak,
                "private_bytes": memory.private}


def power_state():
    # Actual AC state plus selected Windows power scheme; operator records
    # the additional Windows power-mode slider and thermal conditions.
    class Power(ctypes.Structure):
        _fields_ = [("ac", ctypes.c_ubyte), ("flag", ctypes.c_ubyte),
                    ("percent", ctypes.c_ubyte), ("saver", ctypes.c_ubyte),
                    ("remaining", ctypes.c_uint32), ("full", ctypes.c_uint32)]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.GetSystemPowerStatus.argtypes = [ctypes.POINTER(Power)]
    kernel.GetSystemPowerStatus.restype = ctypes.c_int
    state = Power()
    if not kernel.GetSystemPowerStatus(ctypes.byref(state)) or state.ac not in (0, 1):
        raise RuntimeError("AC state unavailable")
    command = subprocess.check_output(["powercfg", "/getactivescheme"], timeout=10)
    guid = re.search(rb"[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}", command)
    if not guid:
        raise RuntimeError("active power scheme unavailable")
    return {"ac": bool(state.ac), "saver": state.saver,
            "scheme": guid.group().decode("ascii").lower()}


def collect(args):
    if os.name != "nt":
        raise RuntimeError("collect requires a physical Windows desktop; use self-test elsewhere")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        raise ValueError("revision must be a full lowercase Git SHA")
    if not 10 <= args.duration <= 120 or args.pair < 1:
        raise ValueError("duration must be 10..120 seconds; pair must be positive")
    exe, fixture = args.exe.resolve(strict=True), args.fixture.resolve(strict=True)
    if exe.name.lower() not in ("nodes3d.exe", "nodes.exe"):
        raise ValueError("expected NODES3D.exe")
    if fixture.suffix.lower() != ".morph":
        raise ValueError("expected a native .morph fixture")
    if len(read_json(fixture)["graph"]["nodes"]) != args.nodes:
        raise ValueError("fixture node count mismatch")
    output = args.output.resolve()
    output.mkdir()  # never overwrite existing evidence
    copy = output / "fixture.morph"
    shutil.copyfile(fixture, copy)
    profile = output / "ui-profile.json"
    local = output / "local-profile"
    local.mkdir()
    roaming = output / "roaming-profile"
    roaming.mkdir()
    env = dict(os.environ, LOCALAPPDATA=str(local), APPDATA=str(roaming))
    metadata = {"machine": args.machine, "power_note": args.power,
                "display_note": args.display, "build_note": args.build,
                "os": platform.platform(), "cpu": platform.processor(),
                "logical_cpus": os.cpu_count(), "nodes": args.nodes,
                "scenario": args.scenario, "duration": args.duration,
                "fixture_sha256": sha256(copy), "power_state": power_state(),
                "collector_sha256": sha256(Path(__file__))}
    report = {"schema": SCHEMA, "status": "FAILED", "revision": args.revision,
              "revision_provenance": "operator-declared; retain build log",
              "binary_sha256": sha256(exe), "pair": args.pair, "role": args.role,
              "environment": metadata, "rows": []}
    child, counters = None, None
    try:
        child = subprocess.Popen([str(exe), str(copy), "--ui-profile", str(profile)],
                                 cwd=output, env=env)
        counters = WindowsCounters(child.pid)
        print("Wait for the graph and evaluation to finish, then settle at least 20 s.")
        input("Press Enter when the canvas is settled and you are ready: ")
        print("IDLE: leave mouse and keyboard untouched." if args.scenario == "idle"
              else "PAN-ZOOM: perform the fixed gesture sequence in the protocol.")
        print("Return to NODES now; sampling starts in 5 s.", flush=True)
        time.sleep(5)
        report["started_utc"] = utc_now()
        start = time.monotonic()
        for index in range(args.duration + 1):
            time.sleep(max(0.0, start + index - time.monotonic()))
            if child.poll() is not None:
                raise RuntimeError("NODES exited during measurement")
            row = counters.read()
            row["seconds"] = 0.0 if index == 0 else time.monotonic() - start
            report["rows"].append(row)
        report["ended_utc"] = utc_now()
        if power_state() != metadata["power_state"]:
            raise RuntimeError("power state changed")
        report["metrics"] = summarize(report["rows"], metadata["logical_cpus"], args.duration)
        print("Sampling finished. Close the isolated NODES window without saving.", flush=True)
        if child.wait(timeout=60) != 0:
            raise RuntimeError("NODES did not exit successfully")
        if not profile.is_file() or read_json(profile).get("schema") != 1:
            raise RuntimeError("missing UI callback evidence")
        if sha256(copy) != metadata["fixture_sha256"]:
            raise RuntimeError("fixture modified during session")
        report["ui_profile_sha256"] = sha256(profile)
        report["status"] = "MEASURED"
    except BaseException as error:
        report["error"] = str(error)
        raise
    finally:
        if counters is not None:
            counters.close()
        if child is not None and child.poll() is None:
            child.kill()  # only our isolated, disposable child
            child.wait()
        write_json(output / "session.json", report)


def paired_result(base, candidate, floor):
    b, c = statistics.median(base), statistics.median(candidate)
    exceed = sum(y - x > max(floor, 0.25 * x) for x, y in zip(base, candidate))
    median_exceed = c - b > max(floor, 0.25 * b)
    majority = exceed >= math.ceil(len(base) * 0.8)
    status = ("REGRESSION" if majority and median_exceed else
              "INCONCLUSIVE" if majority or median_exceed else "PASS")
    return {"baseline": base, "candidate": candidate, "baseline_p50": b,
            "candidate_p50": c, "exceeding_pairs": exceed, "status": status}


def compare(base, candidate):
    if len(base) != len(candidate) or len(base) < MIN_PAIRS:
        raise ValueError("at least five complete paired sessions required")
    base, candidate = (sorted(group, key=lambda row: row["pair"])
                       for group in (base, candidate))
    if [r["pair"] for r in base] != list(range(1, len(base) + 1)) or [
        r["pair"] for r in candidate] != list(range(1, len(base) + 1)):
        raise ValueError("pair IDs must be unique and consecutive")
    environment = base[0]["environment"]
    for group, role in ((base, "base"), (candidate, "candidate")):
        for row in group:
            if (row["schema"] != SCHEMA or row["status"] != "MEASURED"
                    or row["role"] != role or row["environment"] != environment
                    or row["revision"] != group[0]["revision"]
                    or row["binary_sha256"] != group[0]["binary_sha256"]):
                raise ValueError("incompatible environment, provenance or failed session")
    if base[0]["revision"] == candidate[0]["revision"]:
        raise ValueError("use distinct source revisions for a regression comparison")
    end = None
    for i, (b, c) in enumerate(zip(base, candidate)):
        first, second = (b, c) if i % 2 == 0 else (c, b)
        times = [dt.datetime.fromisoformat(row[key]) for row in (first, second)
                 for key in ("started_utc", "ended_utc")]
        if not times[0] < times[1] <= times[2] < times[3] or (
                end is not None and times[0] < end):
            raise ValueError("sessions must be interleaved AB/BA, without overlap")
        end = times[-1]

    def extract(group, key):
        return [summarize(r["rows"], environment["logical_cpus"],
                          environment["duration"])[key] for r in group]

    metrics = {key: paired_result(extract(base, key), extract(candidate, key), floor)
               for key, floor in FLOORS.items()}
    statuses = [m["status"] for m in metrics.values()]
    cpu = metrics["cpu_mean_percent"]["candidate_p50"]
    return {"schema": SCHEMA, "environment": environment,
            "baseline_revision": base[0]["revision"], "candidate_revision": candidate[0]["revision"],
            "baseline_binary_sha256": base[0]["binary_sha256"],
            "candidate_binary_sha256": candidate[0]["binary_sha256"],
            "thresholds": {"relative": 0.25, "paired_fraction": 0.8, "absolute": FLOORS},
            "metrics": metrics,
            "gate": "REGRESSION" if "REGRESSION" in statuses else (
                "INCONCLUSIVE" if "INCONCLUSIVE" in statuses else "PASS"),
            "goals": {"idle_cpu_below_1_percent": (
                "MET" if cpu < 1 else "NOT_MET") if environment["scenario"] == "idle"
                else "NOT_MEASURED_IN_THIS_SCENARIO",
                "startup_within_1_second": "NOT_MEASURED",
                "presented_60_fps": "NOT_MEASURED",
                "major_operations_10x": "NOT_MEASURED",
                "rhino_grasshopper_comparison": "NOT_MEASURED"}}


def markdown(result):
    lines = ["# Desktop resource comparison", "", "Gate: " + result["gate"], "",
             "| Metric | Baseline p50 | Candidate p50 | Gate |",
             "|---|---:|---:|---|"]
    for key, value in result["metrics"].items():
        lines.append("| {} | {:.3f} | {:.3f} | {} |".format(
            key, value["baseline_p50"], value["candidate_p50"], value["status"]))
    lines += ["", "## Goals", ""]
    lines += ["- " + key + ": " + value for key, value in result["goals"].items()]
    return "\n".join(lines) + "\n"


def self_test():
    # Synthetic input tests the accounting and gate, not NODES performance.
    rows = [{"seconds": i, "cpu_seconds": i * 0.08, "working_bytes": 100 * MIB,
             "peak_bytes": 120 * MIB, "private_bytes": 90 * MIB} for i in range(11)]
    summary = summarize(rows, 8, 10)
    assert math.isclose(summary["cpu_mean_percent"], 1.0)
    assert math.isclose(summary["cpu_p95_percent"], 1.0)
    assert summary["peak_observed_mib"] == 120
    assert paired_result([10] * 5, [14] * 5, 1)["status"] == "REGRESSION"
    assert paired_result([10] * 5, [10] * 5, 1)["status"] == "PASS"
    assert paired_result([10] * 5, [14, 14, 14, 10, 10], 1)["status"] == "INCONCLUSIVE"
    for bad in (rows[:-3], rows[:5] + rows[6:9] + [rows[-1]],
                [dict(row, cpu_seconds=float("nan")) for row in rows]):
        try:
            summarize(bad, 8, 10)
        except ValueError:
            pass
        else:
            raise AssertionError("invalid sample accepted")
    env = {"logical_cpus": 8, "duration": 10, "scenario": "idle"}
    origin = dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc)
    groups = [[], []]
    for i in range(5):
        for role in (0, 1) if i % 2 == 0 else (1, 0):
            offset = 40 * i + (20 if role != i % 2 else 0)
            start = origin + dt.timedelta(seconds=offset)
            groups[role].append({"schema": SCHEMA, "status": "MEASURED",
                "pair": i + 1, "role": ("base", "candidate")[role],
                "revision": str(role) * 40, "binary_sha256": str(role) * 64,
                "environment": dict(env), "rows": rows,
                "started_utc": start.isoformat(),
                "ended_utc": (start + dt.timedelta(seconds=10)).isoformat()})
    result = compare(*groups)
    assert result["gate"] == "PASS"
    assert result["goals"]["presented_60_fps"] == "NOT_MEASURED"
    groups[1][0]["environment"]["duration"] = 20
    try:
        compare(*groups)
    except ValueError:
        pass
    else:
        raise AssertionError("environment mismatch accepted")
    print("Synthetic contract tests passed (no product performance measured)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("self-test")
    run = commands.add_parser("collect")
    for name in ("exe", "fixture", "output"):
        run.add_argument("--" + name, type=Path, required=True)
    for name in ("revision", "machine", "power", "display", "build"):
        run.add_argument("--" + name, required=True)
    run.add_argument("--nodes", choices=SCALES, type=int, required=True)
    run.add_argument("--scenario", choices=SCENARIOS, required=True)
    run.add_argument("--role", choices=("base", "candidate"), required=True)
    run.add_argument("--pair", type=int, required=True)
    run.add_argument("--duration", type=int, default=30)
    gate = commands.add_parser("compare")
    gate.add_argument("--base", type=Path, nargs="+", required=True)
    gate.add_argument("--candidate", type=Path, nargs="+", required=True)
    gate.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "self-test":
        self_test()
    elif args.command == "collect":
        collect(args)
    else:
        result = compare([read_json(p) for p in args.base],
                         [read_json(p) for p in args.candidate])
        args.output.mkdir()
        write_json(args.output / "comparison.json", result)
        (args.output / "comparison.md").write_text(markdown(result), encoding="utf-8")
        print(markdown(result))
        return 0 if result["gate"] == "PASS" else 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
