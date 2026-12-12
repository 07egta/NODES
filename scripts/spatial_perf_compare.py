"""Isolated same-host base/head release measurements; never time the compiler."""
import ctypes
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

BASE = "29305e2b9b9015ac1143966cab004438eed03623"
GEOM = Path("crates/sc-geom/tests/spatial_query_perf.rs")
PRED = Path("tests/spatial_predicate_perf.rs")


def command(args, cwd):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def geom_exe(root):
    args = ["cargo", "test", "--release", "--locked", "-p", "solidcraft-geom",
            "--test", "spatial_query_perf", "--no-run", "--message-format=json"]
    result = subprocess.run(args, cwd=root, stdout=subprocess.PIPE, text=True, check=True)
    for line in result.stdout.splitlines():
        data = json.loads(line)
        if (data.get("reason") == "compiler-artifact"
                and data.get("target", {}).get("name") == "spatial_query_perf"
                and data.get("executable")):
            return Path(data["executable"])
    raise RuntimeError("Cargo did not identify the test executable")


def pred_exe(root):
    # Compile the identical production module directly to isolate predicates
    # from the GUI and native geometry dependencies. The root integration
    # test is additionally built by the existing Check workflow.
    harness = root / "tests" / "_spatial_predicate_standalone.rs"
    original = (root / PRED).read_text(encoding="utf-8")
    harness.write_text(original.replace("use nodes::robust_geometry::",
        '#[path = "../src/robust_geometry.rs"]\nmod robust_geometry;\nuse robust_geometry::', 1), encoding="utf-8")
    exe = root / ("predicate_bench.exe" if os.name == "nt" else "predicate_bench")
    subprocess.run(["rustc", "--edition=2024", "--test", "-C", "opt-level=3", "-C",
                    "lto=fat", "-C", "codegen-units=1", str(harness), "-o", str(exe)], cwd=root, check=True)
    return exe


def windows_peak(process):
    from ctypes import wintypes
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
            (name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                "PagefileUsage", "PeakPagefileUsage")]
    counters = Counters()
    counters.cb = ctypes.sizeof(counters)
    ok = ctypes.windll.psapi.GetProcessMemoryInfo(
        wintypes.HANDLE(int(process._handle)), ctypes.byref(counters), counters.cb)
    return counters.PeakWorkingSetSize if ok else None


def measured(exe, name, output):
    log = output / (name + ".log")
    args = [str(exe), "--ignored", "--nocapture", "--test-threads=1"]
    if os.name != "nt":
        args = ["/usr/bin/time", "-v", "-o", str(output / (name + ".memory.txt"))] + args
    with log.open("w", encoding="utf-8") as stream:
        proc = subprocess.Popen(args, stdout=stream, stderr=subprocess.STDOUT)
        peak = None
        if os.name == "nt":
            while proc.poll() is None:
                sample = windows_peak(proc)
                if sample is not None:
                    peak = max(peak or 0, sample)
                time.sleep(0.01)
            sample = windows_peak(proc)
            if sample is not None:
                peak = max(peak or 0, sample)
            (output / (name + ".memory.txt")).write_text(
                f"peak_working_set_observed_bytes={peak}; sampled process peak counter every 10 ms; unavailable=None\n")
        status = proc.wait()
    print(log.read_text(encoding="utf-8", errors="replace"), flush=True)
    if status:
        raise RuntimeError(f"{name} failed with {status}")


def main():
    baseline, candidate, output = (Path(x).resolve() for x in sys.argv[1:])
    output.mkdir(parents=True, exist_ok=True)
    expected = os.environ["SPATIAL_HEAD_SHA"]
    if (command(["git", "rev-parse", "HEAD"], baseline) != BASE
            or command(["git", "rev-parse", "HEAD"], candidate) != expected):
        raise RuntimeError("SHA mismatch")
    cpu = platform.processor() or os.environ.get("PROCESSOR_IDENTIFIER", "")
    if Path("/proc/cpuinfo").exists():
        cpu = next((line for line in Path("/proc/cpuinfo").read_text().splitlines()
                    if line.startswith("model name")), cpu)
    (output / "environment.txt").write_text(
        f"base={BASE}\nhead={expected}\nplatform={platform.platform()}\n"
        f"cpu={cpu}\nrust={command(['rustc', '--version', '--verbose'], candidate)}\n",
        encoding="utf-8")
    for relative in [GEOM, PRED]:
        if (baseline / relative).exists():
            raise RuntimeError(f"unexpected baseline harness collision: {relative}")
        shutil.copyfile(candidate / relative, baseline / relative)
    # Build both before timing to exclude compilation from the workload.
    executables = [(label, root, geom_exe(root), pred_exe(root))
                   for label, root in [("base", baseline), ("head", candidate)]]
    for label, root, geom, pred in executables:
        if label == "head":
            for exe in [geom, pred]:
                subprocess.run([str(exe), "--test-threads=1"], cwd=root, check=True)
        measured(geom, label + "-bvh", output)
        measured(pred, label + "-predicates", output)


if __name__ == "__main__":
    main()
