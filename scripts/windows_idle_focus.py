"""Focused Windows idle-window CPU experiment; not a general profiler."""
import argparse
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import unittest

STATES = ("foreground", "background", "minimized")


def classify(visible, iconic, foreground_same):
    if not visible or foreground_same is None:
        return "unknown"
    if iconic:
        return "unknown" if foreground_same else "minimized"
    return "foreground" if foreground_same else "background"


def summarize(samples, logical_cpus, seconds):
    if logical_cpus < 1 or len(samples) != seconds + 1:
        raise ValueError("incomplete sample series")
    for a, b in zip(samples, samples[1:]):
        if not 0 < b["monotonic_ns"] - a["monotonic_ns"] <= 2_000_000_000:
            raise ValueError("irregular sample interval")
        if b["cpu_100ns"] < a["cpu_100ns"]:
            raise ValueError("CPU counter moved backwards")
    first, last = samples[0], samples[-1]
    wall = (last["monotonic_ns"] - first["monotonic_ns"]) / 1e9
    if wall < seconds * 0.95:
        raise ValueError("sampling ended early")
    cpu = (last["cpu_100ns"] - first["cpu_100ns"]) / 1e7
    return {
        "wall_seconds": wall,
        "process_cpu_seconds": cpu,
        "one_core_percent": 100 * cpu / wall,
        "all_logical_cpus_percent": 100 * cpu / wall / logical_cpus,
    }


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fixture_nodes(path):
    if path.suffix.lower() != ".morph":
        raise ValueError("expected a native .morph fixture")
    project = json.loads(path.read_text(encoding="utf-8"))
    nodes = project["graph"]["nodes"]
    if not isinstance(nodes, list):
        raise ValueError("invalid fixture node list")
    return len(nodes)


class LastInput(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.UINT), ("dwTime", wintypes.DWORD)]


class Windows:
    def __init__(self):
        self.user = ctypes.WinDLL("user32", use_last_error=True)
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.user.GetForegroundWindow.argtypes = []
        self.user.GetForegroundWindow.restype = wintypes.HWND
        self.user.GetWindowThreadProcessId.argtypes = [
            wintypes.HWND, ctypes.POINTER(wintypes.DWORD)
        ]
        self.user.GetWindowThreadProcessId.restype = wintypes.DWORD
        for name in ("IsWindowVisible", "IsIconic", "IsWindow"):
            function = getattr(self.user, name)
            function.argtypes = [wintypes.HWND]
            function.restype = wintypes.BOOL
        self.user.GetLastInputInfo.argtypes = [ctypes.POINTER(LastInput)]
        self.user.GetLastInputInfo.restype = wintypes.BOOL
        self.kernel.OpenProcess.argtypes = [
            wintypes.DWORD, wintypes.BOOL, wintypes.DWORD
        ]
        self.kernel.OpenProcess.restype = wintypes.HANDLE
        self.kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        self.kernel.CloseHandle.restype = wintypes.BOOL
        self.kernel.GetProcessTimes.argtypes = [
            wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)
        ]
        self.kernel.GetProcessTimes.restype = wintypes.BOOL

    def pid(self, hwnd):
        if not hwnd:
            return None
        pid = wintypes.DWORD()
        if not self.user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid)):
            return None
        return pid.value or None

    def state(self, hwnd, pid):
        if not self.user.IsWindow(hwnd) or self.pid(hwnd) != pid:
            return "unknown"
        front = self.user.GetForegroundWindow()
        front_pid = self.pid(front)
        same = front == hwnd if front_pid is not None else None
        if front_pid == pid and front != hwnd:
            return "unknown"  # A NODES dialog is not an idle canvas.
        return classify(
            bool(self.user.IsWindowVisible(hwnd)),
            bool(self.user.IsIconic(hwnd)),
            same,
        )

    def last_input(self):
        info = LastInput(ctypes.sizeof(LastInput), 0)
        if not self.user.GetLastInputInfo(ctypes.byref(info)):
            raise ctypes.WinError(ctypes.get_last_error())
        return info.dwTime

    def cpu_ticks(self, handle):
        creation, exit_time, kernel, user = (wintypes.FILETIME() for _ in range(4))
        if not self.kernel.GetProcessTimes(
            handle, *(ctypes.byref(x) for x in (creation, exit_time, kernel, user))
        ):
            raise ctypes.WinError(ctypes.get_last_error())
        return sum((x.dwHighDateTime << 32) | x.dwLowDateTime for x in (kernel, user))


def ensure_state(win, proc, hwnd, expected, last_input):
    if proc.poll() is not None:
        raise RuntimeError("NODES exited during sampling")
    if win.state(hwnd, proc.pid) != expected:
        raise RuntimeError("window state changed or could not be verified")
    if win.last_input() != last_input:
        raise RuntimeError("desktop input occurred during the idle interval")


def collect_fixture(win, args, fixture, directory, report, logical_cpus):
    directory.mkdir()
    copy = directory / "project.morph"
    shutil.copyfile(fixture, copy)
    copy_hash = digest(copy)
    profile = directory / "profile"
    profile.mkdir()
    env = dict(os.environ, LOCALAPPDATA=str(profile), APPDATA=str(profile))
    proc = subprocess.Popen([str(args.exe), str(copy)], env=env, cwd=args.exe.parent)
    handle = None
    try:
        input("Open and settle the disposable project, dismiss any tutorial without "
              "editing the project, then press Enter here and focus NODES within 5 s: ")
        time.sleep(5)
        hwnd = win.user.GetForegroundWindow()
        if win.pid(hwnd) != proc.pid or win.state(hwnd, proc.pid) != "foreground":
            raise RuntimeError("could not identify the launched NODES window")
        handle = win.kernel.OpenProcess(0x1000, False, proc.pid)
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())
        states = tuple(reversed(STATES)) if args.reverse else STATES
        for state in states:
            input(f"Press Enter and put NODES into {state} within 5 s; "
                  "then do not touch keyboard or mouse: ")
            time.sleep(5)
            last_input = win.last_input()
            for _ in range(args.settle):
                ensure_state(win, proc, hwnd, state, last_input)
                time.sleep(1)
            samples = []
            start = time.monotonic_ns()
            for index in range(args.seconds + 1):
                delay = (start + index * 1_000_000_000 - time.monotonic_ns()) / 1e9
                if delay > 0:
                    time.sleep(delay)
                ensure_state(win, proc, hwnd, state, last_input)
                samples.append({
                    "monotonic_ns": time.monotonic_ns(),
                    "cpu_100ns": win.cpu_ticks(handle),
                    "state": state,
                })
            metrics = summarize(samples, logical_cpus, args.seconds)
            report["sessions"].append({
                "fixture": directory.name, "fixture_sha256": copy_hash,
                "nodes": fixture_nodes(copy), "state": state,
                "samples": samples, "metrics": metrics,
            })
            print(f"{directory.name}/{state}: {metrics['all_logical_cpus_percent']:.4f}% "
                  "(all logical CPUs)", flush=True)
        if digest(copy) != copy_hash or digest(fixture) != copy_hash:
            raise RuntimeError("fixture bytes changed")
    finally:
        if handle:
            win.kernel.CloseHandle(handle)
        if proc.poll() is None:
            # Only this disposable process, never another NODES instance.
            proc.terminate()
            proc.wait(timeout=10)


def collect(args):
    if sys.platform != "win32":
        raise RuntimeError("physical interactive Windows desktop required")
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        raise ValueError("full lowercase Git revision required")
    if not 15 <= args.seconds <= 300 or not 20 <= args.settle <= 300:
        raise ValueError("seconds 15-300; settle 20-300")
    args.exe = args.exe.resolve(strict=True)
    args.empty = args.empty.resolve(strict=True)
    args.normal = args.normal.resolve(strict=True)
    if fixture_nodes(args.empty) != 0 or fixture_nodes(args.normal) <= 0:
        raise ValueError("empty and normal fixtures must have zero and nonzero nodes")
    logical_cpus = os.cpu_count()
    if not logical_cpus:
        raise RuntimeError("logical CPU count unavailable")
    exe_hash = digest(args.exe)
    args.output = args.output.resolve()
    args.output.mkdir(parents=False, exist_ok=False)
    report = {
        "status": "invalid", "revision_operator_declared": args.revision,
        "exe_sha256": exe_hash, "logical_cpus": logical_cpus,
        "machine": args.machine, "power": args.power, "display": args.display,
        "settle_seconds": args.settle, "sample_seconds": args.seconds,
        "reverse": args.reverse, "sessions": [],
    }
    try:
        win = Windows()
        fixtures = [("empty", args.empty), ("normal", args.normal)]
        if args.reverse:
            fixtures.reverse()
        for label, fixture in fixtures:
            collect_fixture(win, args, fixture, args.output / label, report, logical_cpus)
        if digest(args.exe) != exe_hash or len(report["sessions"]) != 6:
            raise RuntimeError("executable changed or matrix incomplete")
        report["status"] = "complete"
    except BaseException as exc:
        report["error"] = str(exc)
        raise
    finally:
        with (args.output / "report.json").open("x", encoding="utf-8") as output:
            json.dump(report, output, ensure_ascii=False, indent=2, allow_nan=False)
            output.write("\n")


class ContractTests(unittest.TestCase):
    def test_window_states(self):
        self.assertEqual(classify(True, False, True), "foreground")
        self.assertEqual(classify(True, False, False), "background")
        self.assertEqual(classify(True, True, False), "minimized")
        self.assertEqual(classify(True, True, True), "unknown")
        self.assertEqual(classify(False, False, False), "unknown")
        self.assertEqual(classify(True, False, None), "unknown")

    def test_cpu_denominator(self):
        samples = [
            {"monotonic_ns": i * 1_000_000_000, "cpu_100ns": i * 5_000_000}
            for i in range(3)
        ]
        result = summarize(samples, 8, 2)
        self.assertEqual(result["process_cpu_seconds"], 1)
        self.assertEqual(result["one_core_percent"], 50)
        self.assertEqual(result["all_logical_cpus_percent"], 6.25)

    def test_invalid_series(self):
        start = {"monotonic_ns": 0, "cpu_100ns": 10}
        for end in (
            {"monotonic_ns": 1_000_000_000, "cpu_100ns": 9},
            {"monotonic_ns": 3_000_000_000, "cpu_100ns": 10},
            {"monotonic_ns": 1, "cpu_100ns": 10},
        ):
            with self.assertRaises(ValueError):
                summarize([start, end], 8, 1)
        with self.assertRaises(ValueError):
            summarize([start], 8, 1)

    @unittest.skipUnless(sys.platform == "win32", "Windows ABI only")
    def test_win32_cpu_counter(self):
        win = Windows()
        handle = win.kernel.OpenProcess(0x1000, False, os.getpid())
        self.assertTrue(handle)
        try:
            first = win.cpu_ticks(handle)
            sum(i * i for i in range(100_000))
            self.assertGreaterEqual(win.cpu_ticks(handle), first)
        finally:
            win.kernel.CloseHandle(handle)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("self-test")
    run = sub.add_parser("collect")
    for name in ("exe", "empty", "normal", "output"):
        run.add_argument(f"--{name}", type=Path, required=True)
    for name in ("revision", "machine", "power", "display"):
        run.add_argument(f"--{name}", required=True)
    run.add_argument("--seconds", type=int, default=30)
    run.add_argument("--settle", type=int, default=20)
    run.add_argument("--reverse", action="store_true")
    args = parser.parse_args()
    if args.command == "self-test":
        unittest.main(argv=[sys.argv[0]], verbosity=2)
    else:
        collect(args)


if __name__ == "__main__":
    main()
