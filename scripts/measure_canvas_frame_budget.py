#!/usr/bin/env python3
"""Development-only paired release measurements; no application dependency."""
import argparse
import ctypes
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import tomllib


CANVAS = re.compile(
    r"canvas nodes=(\d+) edges=(\d+) mode=(\w+) frames=(\d+) "
    r"p50_ms=([\d.]+) p95_ms=([\d.]+) p99_ms=([\d.]+) "
    r"shapes_mean=([\d.]+) primitives_mean=([\d.]+)"
)
PREVIEW = re.compile(
    r"preview (\w+) triangles=(\d+) samples=(\d+) "
    r"p50_ms=([\d.]+) p95_ms=([\d.]+) p99_ms=([\d.]+)"
)


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def overlay_fixture(base, candidate):
    # Same benchmark code on both revisions; do not cherry-pick product changes.
    dest = base / "src" / "canvas_frame_budget_tests.rs"
    shutil.copyfile(candidate / "src" / dest.name, dest)
    module = base / "src" / "canvas.rs"
    original = module.read_text(encoding="utf-8")
    declaration = '#[path = "canvas_frame_budget_tests.rs"]'
    if declaration not in original:
        module.write_text(
            original.rstrip() + "\n\n#[cfg(test)]\n" + declaration
            + "\nmod frame_budget_tests;\n",
            encoding="utf-8",
        )
    changed = git(base, "status", "--porcelain", "--untracked-files=all")
    for line in changed.splitlines():
        if line[3:] not in {"src/canvas.rs", "src/canvas_frame_budget_tests.rs"}:
            raise RuntimeError(f"unexpected baseline change: {line}")
    return changed


def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def compile_test(root, target, evidence, label):
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    output = evidence / f"{label}-build.jsonl"
    errors = evidence / f"{label}-build.stderr.log"
    with output.open("w", encoding="utf-8") as stdout, errors.open(
        "w", encoding="utf-8"
    ) as stderr:
        subprocess.run(
            ["cargo", "test", "--release", "--locked", "--bin", gui_binary(root),
             "--no-run", "--message-format=json"],
            cwd=root, env=env, stdout=stdout, stderr=stderr, check=True,
        )
    binaries = []
    for line in output.read_text(encoding="utf-8").splitlines():
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (item.get("reason") == "compiler-artifact"
                and item.get("target", {}).get("name") == gui_binary(root)
                and item.get("profile", {}).get("test")
                and item.get("executable")):
            binaries.append(Path(item["executable"]))
    if len(binaries) != 1:
        raise RuntimeError(f"{label}: expected one test executable: {binaries}")
    original = binaries[0]
    saved = original.with_name(f"canvas-budget-{label}{original.suffix}")
    shutil.copy2(original, saved)
    return saved


def run_test(binary, root, args, log, count=None):
    env = os.environ.copy()
    env.pop("NODES_CANVAS_BENCH_COUNT", None)
    if count is not None:
        env["NODES_CANVAS_BENCH_COUNT"] = str(count)
    # Preserve native-library lookup when executing the compiled libtest directly.
    for key in ("PATH", "LD_LIBRARY_PATH"):
        env[key] = str(binary.parent) + os.pathsep + env.get(key, "")
    cmd = [str(binary), *args, "--test-threads=1", "--nocapture"]
    peak = None
    method = "not available"
    mem = log.with_suffix(".rss.txt")
    if sys.platform.startswith("linux") and Path("/usr/bin/time").exists():
        cmd = ["/usr/bin/time", "-f", "%M", "-o", str(mem), "--", *cmd]
        method = "GNU time maximum resident set (KiB)"
    with log.open("w", encoding="utf-8") as out:
        proc = subprocess.Popen(cmd, cwd=root, env=env, stdout=out,
                                stderr=subprocess.STDOUT)
        if sys.platform == "win32":
            peak = windows_peak_kib(proc)
            method = "Win32 sampled process PeakWorkingSetSize lower bound (KiB)"
        rc = proc.wait()
    if mem.exists():
        peak = int(mem.read_text(encoding="utf-8").strip())
    output = log.read_text(encoding="utf-8", errors="replace")
    print(output, flush=True)
    if rc:
        raise RuntimeError(f"{log.name}: test executable exited {rc}")
    if not re.search(r"test result: ok\.\s+[1-9]\d* passed", output):
        raise RuntimeError(f"{log.name}: no passing test was observed")
    return output, {"peak_rss_kib": peak, "memory_method": method}


def windows_peak_kib(proc):
    # Query only this child, not the build process or other runner activity.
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

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    psapi.GetProcessMemoryInfo.argtypes = [
        wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD,
    ]
    psapi.GetProcessMemoryInfo.restype = wintypes.BOOL
    handle = kernel.OpenProcess(0x0400 | 0x0010, False, proc.pid)
    if not handle:
        return None
    peak = None
    try:
        while True:
            info = Counters()
            info.cb = ctypes.sizeof(info)
            if psapi.GetProcessMemoryInfo(handle, ctypes.byref(info), info.cb):
                peak = max(peak or 0, (info.PeakWorkingSetSize + 1023) // 1024)
            if proc.poll() is not None:
                break
            time.sleep(0.02)
    finally:
        kernel.CloseHandle(handle)
    return peak


def quantiles(values):
    p50, p95, p99 = map(float, values)
    if not (0 <= p50 <= p95 <= p99 and all(map(math.isfinite, (p50, p95, p99)))):
        raise RuntimeError(f"invalid percentiles {values}")
    return {"p50_ms": p50, "p95_ms": p95, "p99_ms": p99}


def canvas_rows(output, count):
    rows = []
    for n, edges, mode, frames, p50, p95, p99, shapes, primitives in CANVAS.findall(output):
        if int(n) != count or int(edges) != count or int(frames) < 100:
            raise RuntimeError("invalid canvas workload or insufficient frames")
        rows.append({
            "nodes": int(n), "edges": int(edges), "mode": mode, "frames": int(frames),
            **quantiles((p50, p95, p99)), "shapes_mean": float(shapes),
            "primitives_mean": float(primitives),
        })
    if sorted(row["mode"] for row in rows) != ["drag", "pan", "select", "zoom"]:
        raise RuntimeError("missing or duplicate canvas measurement modes")
    return rows


def preview_rows(output):
    rows = []
    for mode, tris, samples, p50, p95, p99 in PREVIEW.findall(output):
        if int(tris) != 20_000 or int(samples) < 100:
            raise RuntimeError("invalid preview workload or insufficient samples")
        rows.append({"mode": mode, "triangles": int(tris), "samples": int(samples),
                     **quantiles((p50, p95, p99))})
    if sorted(row["mode"] for row in rows) != ["full", "reduced"]:
        raise RuntimeError("missing or duplicate preview measurement modes")
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base", required=True, type=Path)
    p.add_argument("--candidate", required=True, type=Path)
    p.add_argument("--base-sha", required=True)
    p.add_argument("--head-sha", required=True)
    p.add_argument("--output", required=True, type=Path)
    args = p.parse_args()
    base, candidate, evidence = (
        path.resolve() for path in (args.base, args.candidate, args.output)
    )
    evidence.mkdir(parents=True, exist_ok=True)
    if git(base, "rev-parse", "HEAD") != args.base_sha:
        raise RuntimeError("baseline checkout SHA mismatch")
    if git(candidate, "rev-parse", "HEAD") != args.head_sha:
        raise RuntimeError("candidate checkout SHA mismatch")
    if git(base, "status", "--porcelain") or git(candidate, "status", "--porcelain"):
        raise RuntimeError("source checkout was dirty before fixture overlay")
    result = {
        "base_sha": args.base_sha, "head_sha": args.head_sha,
        "platform": sys.platform, "runner_os": os.getenv("RUNNER_OS"),
        "runner_arch": os.getenv("RUNNER_ARCH"),
        "compiler": subprocess.check_output(["rustc", "--version", "--verbose"], text=True),
        "scope": "headless CPU draw/tessellation, not OS/GPU presentation",
        "baseline_test_only_overlay": overlay_fixture(base, candidate),
        "canvas": [], "preview": [], "complete": False,
    }
    target = (evidence.parent / "shared-canvas-budget-target").resolve()
    roots = {"base": base, "candidate": candidate}
    def checkpoint():
        (evidence / "results.json").write_text(
            json.dumps(result, indent=2, allow_nan=False) + "\n", encoding="utf-8"
        )
    checkpoint()
    try:
        bins = {label: compile_test(root, target, evidence, label)
                for label, root in roots.items()}
        run_test(bins["base"], base,
                 ["ten_thousand_nodes_keep_selection_and_drag_correct_after_camera_changes"],
                 evidence / "base-correctness.log")
        run_test(bins["candidate"], candidate, ["frame_budget"],
                 evidence / "candidate-correctness.log")
        # Alternate ordering; each process isolates one graph size for RSS.
        for trial, order in enumerate((("base", "candidate"), ("candidate", "base")), 1):
            for count in (100, 1_000, 10_000):
                for label in order:
                    output, memory = run_test(
                        bins[label], roots[label],
                        ["benchmark_canvas_frame_budget_100_1000_10000", "--ignored"],
                        evidence / f"canvas-{trial}-{count}-{label}.log", count,
                    )
                    result["canvas"].append({
                        "trial": trial, "revision": label, "nodes": count,
                        **memory, "measurements": canvas_rows(output, count),
                    })
                    checkpoint()
            output, memory = run_test(
                bins["candidate"], candidate,
                ["benchmark_adaptive_shading_projection", "--ignored"],
                evidence / f"preview-{trial}.log",
            )
            result["preview"].append({
                "trial": trial, **memory, "measurements": preview_rows(output),
            })
            checkpoint()
        result["complete"] = True
    except Exception as exc:
        result["failure"] = str(exc)
        raise
    finally:
        checkpoint()


if __name__ == "__main__":
    main()
