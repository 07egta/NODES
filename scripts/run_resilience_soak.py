#!/usr/bin/env python3
"""Detached NODES soak supervisor and cross-platform process telemetry.

The Rust workload is built separately. This supervisor records process RSS,
peak RSS, thread count and open handles/FDs without third-party Python packages.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone


def write_json(path: Path, value: dict) -> None:
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(json.dumps(value, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    os.replace(temporary, path)


def append_jsonl(path: Path, value: dict) -> None:
    with path.open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(value, sort_keys=True) + "\n")
        stream.flush()


def process_metrics(pid: int) -> dict:
    if os.name == "nt":
        return windows_process_metrics(pid)
    status_path = Path(f"/proc/{pid}/status")
    if not status_path.exists():
        return {
            "rss_bytes": None,
            "peak_rss_bytes": None,
            "thread_count": None,
            "handle_count": None,
            "vram_bytes": None,
        }
    fields = {}
    for line in status_path.read_text(encoding="ascii", errors="replace").splitlines():
        key, separator, value = line.partition(":")
        if separator:
            fields[key] = value.strip()

    def kib(key):
        raw = fields.get(key, "").split()
        return int(raw[0]) * 1024 if raw else None

    try:
        handles = len(list(Path(f"/proc/{pid}/fd").iterdir()))
    except OSError:
        handles = None
    return {
        "rss_bytes": kib("VmRSS"),
        "peak_rss_bytes": kib("VmHWM"),
        "thread_count": int(fields["Threads"]) if fields.get("Threads", "").isdigit() else None,
        "handle_count": handles,
        "vram_bytes": None,
    }


def windows_process_metrics(pid: int) -> dict:
    import ctypes
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    psapi = ctypes.WinDLL("psapi", use_last_error=True)

    class ProcessMemoryCountersEx(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD),
            ("PageFaultCount", wintypes.DWORD),
            ("PeakWorkingSetSize", ctypes.c_size_t),
            ("WorkingSetSize", ctypes.c_size_t),
            ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
            ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
            ("PagefileUsage", ctypes.c_size_t),
            ("PeakPagefileUsage", ctypes.c_size_t),
            ("PrivateUsage", ctypes.c_size_t),
        ]

    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL
    kernel32.GetProcessHandleCount.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    kernel32.GetProcessHandleCount.restype = wintypes.BOOL
    psapi.GetProcessMemoryInfo.argtypes = [
        wintypes.HANDLE,
        ctypes.POINTER(ProcessMemoryCountersEx),
        wintypes.DWORD,
    ]
    psapi.GetProcessMemoryInfo.restype = wintypes.BOOL

    handle = kernel32.OpenProcess(0x0400 | 0x0010, False, pid)
    if not handle:
        return {
            "rss_bytes": None,
            "peak_rss_bytes": None,
            "thread_count": None,
            "handle_count": None,
            "vram_bytes": None,
        }
    try:
        counters = ProcessMemoryCountersEx()
        counters.cb = ctypes.sizeof(counters)
        memory_ok = psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        handle_count = wintypes.DWORD()
        handles_ok = kernel32.GetProcessHandleCount(handle, ctypes.byref(handle_count))
        return {
            "rss_bytes": int(counters.WorkingSetSize) if memory_ok else None,
            "peak_rss_bytes": int(counters.PeakWorkingSetSize) if memory_ok else None,
            "thread_count": windows_thread_count(pid),
            "handle_count": int(handle_count.value) if handles_ok else None,
            "vram_bytes": None,
        }
    finally:
        kernel32.CloseHandle(handle)


def windows_thread_count(pid: int):
    import ctypes
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

    class ThreadEntry32(ctypes.Structure):
        _fields_ = [
            ("dwSize", wintypes.DWORD),
            ("cntUsage", wintypes.DWORD),
            ("th32ThreadID", wintypes.DWORD),
            ("th32OwnerProcessID", wintypes.DWORD),
            ("tpBasePri", wintypes.LONG),
            ("tpDeltaPri", wintypes.LONG),
            ("dwFlags", wintypes.DWORD),
        ]

    kernel32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    kernel32.Thread32First.argtypes = [wintypes.HANDLE, ctypes.POINTER(ThreadEntry32)]
    kernel32.Thread32First.restype = wintypes.BOOL
    kernel32.Thread32Next.argtypes = [wintypes.HANDLE, ctypes.POINTER(ThreadEntry32)]
    kernel32.Thread32Next.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL

    snapshot = kernel32.CreateToolhelp32Snapshot(0x00000004, 0)
    if not snapshot or snapshot == ctypes.c_void_p(-1).value:
        return None
    try:
        entry = ThreadEntry32()
        entry.dwSize = ctypes.sizeof(entry)
        count = 0
        ok = kernel32.Thread32First(snapshot, ctypes.byref(entry))
        while ok:
            if entry.th32OwnerProcessID == pid:
                count += 1
            ok = kernel32.Thread32Next(snapshot, ctypes.byref(entry))
        return count
    finally:
        kernel32.CloseHandle(snapshot)


def pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes

        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel32.OpenProcess.restype = wintypes.HANDLE
        kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
        kernel32.WaitForSingleObject.restype = wintypes.DWORD
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.restype = wintypes.BOOL
        handle = kernel32.OpenProcess(0x00100000, False, pid)
        if not handle:
            return False
        try:
            return kernel32.WaitForSingleObject(handle, 0) == 0x00000102
        finally:
            kernel32.CloseHandle(handle)
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def summarize_resources(path: Path) -> dict:
    samples = []
    if path.exists():
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                samples.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    rss = [item["rss_bytes"] for item in samples if isinstance(item.get("rss_bytes"), int)]
    peaks = [item["peak_rss_bytes"] for item in samples if isinstance(item.get("peak_rss_bytes"), int)]
    threads = [item["thread_count"] for item in samples if isinstance(item.get("thread_count"), int)]
    handles = [item["handle_count"] for item in samples if isinstance(item.get("handle_count"), int)]
    return {
        "resource_samples": len(samples),
        "rss_first_bytes": rss[0] if rss else None,
        "rss_last_bytes": rss[-1] if rss else None,
        "rss_delta_bytes": rss[-1] - rss[0] if len(rss) >= 2 else None,
        "rss_peak_observed_bytes": max(peaks) if peaks else (max(rss) if rss else None),
        "thread_count_min": min(threads) if threads else None,
        "thread_count_max": max(threads) if threads else None,
        "handle_count_min": min(handles) if handles else None,
        "handle_count_max": max(handles) if handles else None,
        "vram_bytes": None,
    }


def read_rust_summary(events_path: Path) -> dict:
    latest = {}
    if events_path.exists():
        for line in events_path.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                event = json.loads(line)
            except json.JSONDecodeError:
                continue
            if event.get("event") == "summary":
                latest = event
    return latest


def validate_options(args) -> None:
    if args.duration_seconds <= 0:
        raise RuntimeError("duration-seconds must be greater than zero")
    if args.sample_seconds <= 0:
        raise RuntimeError("sample-seconds must be greater than zero")
    if args.pressure_mib < 0 or args.pressure_mib > 64:
        raise RuntimeError("pressure-mib must be between 0 and 64")


def supervise(args) -> int:
    validate_options(args)
    state = Path(args.state_dir).resolve()
    state.mkdir(parents=True, exist_ok=True)
    binary = Path(args.binary).resolve()
    if not binary.is_file():
        raise RuntimeError(f"soak binary does not exist: {binary}")

    events_path = state / "events.jsonl"
    stderr_path = state / "workload-stderr.log"
    resources_path = state / "resources.jsonl"
    env = os.environ.copy()
    env["NODES_SOAK_DURATION_SECS"] = str(args.duration_seconds)
    env["NODES_SOAK_SEED"] = str(args.seed)
    env["NODES_SOAK_PRESSURE_BYTES"] = str(args.pressure_mib * 1024 * 1024)
    env["NODES_SOAK_WORKDIR"] = str(state / "workspace")
    env["NODES_SOAK_IDLE_MS"] = "1000"
    env["NODES_SOAK_GPU"] = "1" if args.gpu else "0"

    started_utc = datetime.now(timezone.utc).isoformat()
    started = time.monotonic()
    with events_path.open("wb") as events, stderr_path.open("wb") as errors:
        process = subprocess.Popen(
            [str(binary)],
            cwd=str(Path.cwd()),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=events,
            stderr=errors,
            close_fds=True,
        )
        write_json(state / "workload.pid.json", {"pid": process.pid, "started_utc": started_utc})
        exit_code = None
        while exit_code is None:
            sample = {
                "timestamp_utc": datetime.now(timezone.utc).isoformat(),
                "elapsed_seconds": time.monotonic() - started,
                "pid": process.pid,
                **process_metrics(process.pid),
            }
            append_jsonl(resources_path, sample)
            try:
                exit_code = process.wait(timeout=args.sample_seconds)
            except subprocess.TimeoutExpired:
                continue

    actual = time.monotonic() - started
    rust_summary = read_rust_summary(events_path)
    injected = int(rust_summary.get("fault_injections", 0))
    recovered = int(rust_summary.get("recovery_successes", 0))
    rate = (recovered / injected) if injected else None
    target_met = actual >= args.duration_seconds
    resources = summarize_resources(resources_path)
    delta = resources.get("rss_delta_bytes")
    resources["rss_growth_bytes_per_hour"] = (delta / actual * 3600.0) if delta is not None and actual > 0 else None
    result = {
        "target_seconds": args.duration_seconds,
        "actual_continuous_seconds": actual,
        "met_target_duration": target_met,
        "exit_code": exit_code,
        "crash_count": 0 if exit_code == 0 and target_met else 1,
        "fault_injections": injected,
        "recovery_successes": recovered,
        "recovery_success_rate": rate,
        "gpu_requested": bool(args.gpu),
        "cycle_p50_ms": rust_summary.get("cycle_p50_ms"),
        "cycle_p95_ms": rust_summary.get("cycle_p95_ms"),
        "iterations": rust_summary.get("iterations"),
        "rust_summary": rust_summary,
        "started_utc": started_utc,
        "finished_utc": datetime.now(timezone.utc).isoformat(),
        **resources,
    }
    write_json(state / "summary.json", result)
    return 0 if exit_code == 0 and target_met and (rate is None or rate == 1.0) else 1


def start(args) -> int:
    validate_options(args)
    state = Path(args.state_dir).resolve()
    state.mkdir(parents=True, exist_ok=True)
    shutil.rmtree(state / "workspace", ignore_errors=True)
    if (
        not (state / "summary.json").exists()
        and (state / "supervisor.pid").exists()
        and pid_alive(int((state / "supervisor.pid").read_text(encoding="ascii").strip()))
    ):
        raise RuntimeError("a resilience soak supervisor is already running in this directory")

    for name in (
        "summary.json",
        "events.jsonl",
        "resources.jsonl",
        "workload-stderr.log",
        "supervisor.log",
        "workload.pid.json",
    ):
        try:
            (state / name).unlink()
        except FileNotFoundError:
            pass

    config = {
        "target_seconds": args.duration_seconds,
        "binary": str(Path(args.binary).resolve()),
        "sample_seconds": args.sample_seconds,
        "seed": args.seed,
        "pressure_mib": args.pressure_mib,
        "gpu": bool(args.gpu),
    }
    write_json(state / "config.json", config)
    command = [
        sys.executable,
        str(Path(__file__).resolve()),
        "supervise",
        "--state-dir", str(state),
        "--binary", config["binary"],
        "--duration-seconds", str(args.duration_seconds),
        "--sample-seconds", str(args.sample_seconds),
        "--seed", str(args.seed),
        "--pressure-mib", str(args.pressure_mib),
    ]
    if args.gpu:
        command.append("--gpu")

    with (state / "supervisor.log").open("ab") as log:
        options = {
            "stdin": subprocess.DEVNULL,
            "stdout": log,
            "stderr": subprocess.STDOUT,
            "cwd": str(Path.cwd()),
            "close_fds": True,
        }
        if os.name == "nt":
            options["creationflags"] = (
                getattr(subprocess, "DETACHED_PROCESS", 0)
                | getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
            )
        else:
            options["start_new_session"] = True
        supervisor = subprocess.Popen(command, **options)

    (state / "supervisor.pid").write_text(str(supervisor.pid), encoding="ascii")
    time.sleep(2)
    if not pid_alive(supervisor.pid):
        raise RuntimeError(f"soak supervisor exited during startup; inspect {state / 'supervisor.log'}")
    print(json.dumps({"supervisor_pid": supervisor.pid, "state_dir": str(state), **config}))
    return 0


def wait_for(args) -> int:
    state = Path(args.state_dir).resolve()
    config = json.loads((state / "config.json").read_text(encoding="utf-8"))
    target = int(config["target_seconds"])
    supervisor_pid = int((state / "supervisor.pid").read_text(encoding="ascii").strip())
    deadline = time.monotonic() + args.seconds
    while time.monotonic() < deadline:
        summary_path = state / "summary.json"
        if summary_path.exists():
            summary = json.loads(summary_path.read_text(encoding="utf-8"))
            if summary.get("actual_continuous_seconds", 0) >= target and summary.get("exit_code") == 0:
                return 0
            raise RuntimeError("soak process exited before the requested continuous duration")
        if not pid_alive(supervisor_pid):
            raise RuntimeError("soak supervisor disappeared before writing a summary")
        time.sleep(min(30, max(1, deadline - time.monotonic())))
    return 0


def finish(args) -> int:
    state = Path(args.state_dir).resolve()
    summary_path = state / "summary.json"
    if not summary_path.exists():
        raise RuntimeError("no completed summary; the soak may have been interrupted")
    summary = json.loads(summary_path.read_text(encoding="utf-8"))
    print(json.dumps(summary, sort_keys=True, indent=2))
    if not summary.get("met_target_duration"):
        raise RuntimeError("continuous soak duration was below the requested target")
    if summary.get("exit_code") != 0 or summary.get("crash_count") != 0:
        raise RuntimeError("soak workload did not exit cleanly")
    rate = summary.get("recovery_success_rate")
    if rate is not None and rate != 1.0:
        raise RuntimeError("one or more injected faults did not recover")
    return 0


def self_test(_args) -> int:
    metrics = process_metrics(os.getpid())
    required = ("rss_bytes", "peak_rss_bytes", "thread_count", "handle_count", "vram_bytes")
    if any(key not in metrics for key in required):
        raise RuntimeError("process telemetry schema is incomplete")
    if metrics["rss_bytes"] is None or metrics["rss_bytes"] <= 0:
        raise RuntimeError("could not read this process's resident memory")
    print(json.dumps({"self_test": "passed", "metrics": metrics}, sort_keys=True))
    return 0


def make_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)

    def common(command, internal=False):
        command.add_argument("--state-dir", required=True)
        command.add_argument("--duration-seconds", type=int, default=86400)
        command.add_argument("--sample-seconds", type=int, default=60)
        command.add_argument("--seed", type=int, default=1393)
        command.add_argument("--pressure-mib", type=int, default=16)
        command.add_argument("--gpu", action="store_true")
        if internal:
            command.add_argument("--binary", required=True)

    start_parser = commands.add_parser("start")
    common(start_parser)
    start_parser.add_argument("--binary", required=True)
    start_parser.set_defaults(func=start)

    supervise_parser = commands.add_parser("supervise")
    common(supervise_parser, internal=True)
    supervise_parser.set_defaults(func=supervise)

    wait_parser = commands.add_parser("wait")
    wait_parser.add_argument("--state-dir", required=True)
    wait_parser.add_argument("--seconds", type=int, required=True)
    wait_parser.set_defaults(func=wait_for)

    finish_parser = commands.add_parser("finish")
    finish_parser.add_argument("--state-dir", required=True)
    finish_parser.set_defaults(func=finish)

    test_parser = commands.add_parser("self-test")
    test_parser.set_defaults(func=self_test)
    return parser


def main() -> int:
    args = make_parser().parse_args()
    try:
        return args.func(args)
    except Exception as error:
        print(f"resilience soak supervisor error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
