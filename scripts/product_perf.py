#!/usr/bin/env python3
"""Paired product benchmark collector; Python stdlib only (developer tooling)."""
import argparse
import csv
import ctypes
import hashlib
import json
import math
import os
import platform
import re
import shutil
import signal
import subprocess
import sys
import time
import tomllib
from pathlib import Path

EXAMPLES = ("coverage_perf", "geometry_numeric_benchmark",
            "mesh_topology_benchmark", "product_perf_fixed")
SCHEMA = 1
RELATIVE_LIMIT = 0.25
ABS_MS = 0.5


def command(args, cwd=None, env=None, timeout=7200):
    return subprocess.run(args, cwd=cwd, env=env, check=True, text=True,
                          encoding="utf-8", errors="replace", capture_output=True,
                          timeout=timeout).stdout.strip()


def optional_command(args):
    try:
        return command(args, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return None


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def metadata(machine_class):
    data = {"os": platform.platform(), "arch": platform.machine(),
            "cpu": platform.processor(), "logical_cpus": os.cpu_count(),
            "machine_class_declared": machine_class,
            "rustc": command(["rustc", "-vV"]),
            "cargo": command(["cargo", "-V"]),
            "runner": os.environ.get("RUNNER_OS"),
            "runner_image": os.environ.get("ImageVersion"),
            "flags": {k: v for k, v in os.environ.items()
                      if k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_JOBS",
                               "CARGO_INCREMENTAL", "CARGO_TARGET_CPU")
                      or k.startswith("CARGO_PROFILE_RELEASE_")}}
    if os.name == "nt":
        data["hardware"] = optional_command([
            "powershell", "-NoProfile", "-Command",
            "$ErrorActionPreference='Stop'; "
            "$c=Get-CimInstance Win32_ComputerSystem; "
            "$p=Get-CimInstance Win32_Processor; "
            "$g=Get-CimInstance Win32_VideoController; "
            "[pscustomobject]@{ram_bytes=$c.TotalPhysicalMemory;"
            "cpu=@($p|Select-Object Name,NumberOfCores,NumberOfLogicalProcessors);"
            "gpu=@($g|Select-Object Name,DriverVersion);"
            "os=(Get-CimInstance Win32_OperatingSystem|Select-Object Caption,Version,BuildNumber)}"
            "|ConvertTo-Json -Depth 5 -Compress"])
        data["power_scheme"] = optional_command(["powercfg", "/GETACTIVESCHEME"])
    else:
        data["hardware"] = {"cpuinfo": optional_command(["lscpu"]),
                            "meminfo": optional_command(["head", "-n", "3", "/proc/meminfo"])}
    return data


def positive(value):
    if isinstance(value, bool) or not isinstance(value, (float, int)):
        raise ValueError("non-numeric measurement")
    if not math.isfinite(value) or value < 0:
        raise ValueError("invalid measurement")
    return float(value)


def percentile(values, percent):
    if not values:
        raise ValueError("empty distribution")
    values = sorted(positive(v) for v in values)
    return values[math.ceil(len(values) * percent / 100) - 1]


def summary(values):
    return {"n": len(values), "p50": percentile(values, 50),
            "p95": percentile(values, 95), "p99": percentile(values, 99),
            "min": min(values), "max": max(values),
            "tail_note": "empirical nearest-rank; fewer than 100 observations gives coarse p99"
                         if len(values) < 100 else "empirical nearest-rank"}


def measured(obj):
    if obj.get("status") != "MEASURED":
        raise ValueError("fixture did not pass its invariants")


def parse(example, raw, revision):
    result = {}
    def add(key, val):
        if key in result:
            raise ValueError("duplicate metric: " + key)
        result[key] = positive(val)
    if example == "mesh_topology_benchmark":
        pattern = r"vertices=(\d+),faces=(\d+),summary_ms=([0-9.]+),loops_ms=([0-9.]+)"
        for line in raw.splitlines():
            match = re.fullmatch(pattern, line)
            if not match:
                raise ValueError("unrecognized mesh result: " + line)
            vertices, faces, topology, loops = match.groups()
            add("mesh.topology." + faces, float(topology))
            add("mesh.boundary." + faces, float(loops))
        if len(result) != 6:
            raise ValueError("expected three mesh sizes")
        return result
    data = json.loads(raw)
    measured(data)
    if example != "product_perf_fixed" and data.get("source_revision") != revision:
        raise ValueError("source revision mismatch")
    if example == "coverage_perf":
        if data.get("workload_schema_version") != 2:
            raise ValueError("coverage schema changed")
        for sample in data["samples"]:
            measured(sample)
            for key in ("cold_evaluate_ms", "warm_evaluate_ms", "slider_p50_ms",
                        "slider_p95_ms", "slider_max_ms"):
                add("graph." + str(sample["requested_nodes"]) + "." + key, sample[key])
        if len(result) != 25:
            raise ValueError("coverage graph sizes changed")
        for family, keys in {
            "data_tree": ("validate_topology_ms", "flatten_ms", "graft_ms", "transpose_ms", "unflatten_ms"),
            "mesh": ("topology_audit_ms", "area_center_ms", "subdivide_ms",
                     "refined_area_center_ms", "export_audit_ms"),
            "native_project": ("serialize_pretty_ms", "decode_validate_ms", "save_new_file_ms",
                               "load_new_file_ms", "overwrite_file_ms", "load_overwritten_file_ms")
        }.items():
            obj = data["additional_workloads"][family]
            measured(obj)
            for key in keys:
                add(family + "." + key, obj[key])
    elif example == "geometry_numeric_benchmark":
        if data.get("schema_version") != 1:
            raise ValueError("geometry schema changed")
        for fixture in data["results"]:
            measured(fixture)
            # One within-process median of per-operation batch means per paired run.
            vals = fixture["samples_us_per_operation"]
            if len(vals) != fixture["sample_count"] or not vals:
                raise ValueError("geometry sample count mismatch")
            add("geometry." + fixture["name"], percentile(vals, 50) / 1000)
        if len(result) != 15:
            raise ValueError("geometry fixture count changed")
    else:
        if data.get("schema_version") != 1:
            raise ValueError("fixed fixture schema changed")
        for fixture in data["results"]:
            add(fixture["name"], fixture["ms"])
        if len(result) != 30:
            raise ValueError("fixed fixture count changed")
    return result


def windows_peak(proc):
    """OS high-water working set observed while running; possibly lower bound."""
    from ctypes import wintypes
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (name, ctypes.c_size_t) for name in (
                "peak", "current", "quota_peak_paged", "quota_paged",
                "quota_peak_nonpaged", "quota_nonpaged", "pagefile", "peak_pagefile")]
    fn = ctypes.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo
    fn.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    fn.restype = wintypes.BOOL
    c = Counters()
    c.cb = ctypes.sizeof(c)
    if fn(int(proc._handle), ctypes.byref(c), c.cb):  # CPython Windows Popen handle
        return int(c.peak)
    return None


def execute(exe, args, cwd, env, destination, timeout=600, marker=None):
    # File-backed stdout/stderr avoids pipe deadlocks while polling memory.
    peak, marker_ms = None, None
    mode = "unavailable"
    clock = time.perf_counter
    started = clock()
    cmd = [str(exe), *map(str, args)]
    memory_file = destination.with_suffix(".rss")
    if sys.platform.startswith("linux") and Path("/usr/bin/time").exists():
        cmd = ["/usr/bin/time", "-f", "%M", "-o", str(memory_file), *cmd]
        mode = "gnu_time_peak_rss_bytes"
    with destination.open("wb") as stdout, destination.with_suffix(".stderr").open("wb") as stderr:
        proc = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=stdout, stderr=stderr,
                                start_new_session=(os.name != "nt"))
        try:
            while True:
                if os.name == "nt":
                    try:
                        observed = windows_peak(proc)
                    except (OSError, AttributeError):
                        observed = None
                    if observed is not None and observed > 0:
                        peak = max(peak or 0, observed)
                        mode = "windows_peak_working_set_observed_bytes"
                if marker is not None and marker_ms is None and marker.exists():
                    if "frame-rendered" in marker.read_text(encoding="utf-8").splitlines():
                        marker_ms = (clock() - started) * 1000
                if proc.poll() is not None:
                    break
                if clock() - started > timeout:
                    raise TimeoutError(str(exe) + " exceeded process timeout")
                time.sleep(0.005 if marker is not None else 0.02)
        finally:
            if proc.poll() is None:
                if os.name == "nt":
                    proc.kill()
                else:
                    os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
    if mode == "gnu_time_peak_rss_bytes" and memory_file.exists():
        peak = int(memory_file.read_text().strip()) * 1024
    if proc.returncode:
        raise RuntimeError(f"{exe.name}: exit {proc.returncode}; see {destination.with_suffix('.stderr')}")
    if marker is not None and marker_ms is None:
        raise RuntimeError("startup probe returned without observed rendered-frame marker")
    return destination.read_text(encoding="utf-8"), peak, mode, marker_ms


def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def prepare(root, target, driver_root, output, gui):
    revision = command(["git", "rev-parse", "HEAD"], root)
    if command(["git", "status", "--porcelain", "--untracked-files=all"], root):
        raise ValueError("tracked changes in checkout: " + str(root))
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), NODES_SOURCE_SHA=revision,
               NODES_RUSTC_VERSION=command(["rustc", "--version"]))
    # Same benchmark source on each side. Only the new fixed driver can be copied
    # into an older baseline, and only when absent. Other fixture changes require
    # a new campaign rather than silently comparing different workloads.
    hashes = {}
    injected = None
    try:
        for name in EXAMPLES:
            rel = Path("examples") / (name + ".rs")
            ref = driver_root / rel
            dest = root / rel
            if not dest.exists() and name == "product_perf_fixed":
                shutil.copyfile(ref, dest)
                injected = dest
            if digest(dest) != digest(ref):
                raise ValueError("fixture source changed: " + str(rel))
            hashes[name] = digest(ref)
        args = ["cargo", "build", "--locked", "--release"]
        for name in EXAMPLES:
            args += ["--example", name]
        if gui:
            args += ["--bin", gui_binary(root)]
        with (output / (target.name + "-build.log")).open("wb") as log:
            subprocess.run(args, cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT,
                           check=True, timeout=7200)
    finally:
        if injected is not None:
            injected.unlink()
    # Keep compiled executables but discard intermediate build files before the
    # other revision is built. A clean target directory per side is mandatory.
    keep = output / (target.name + "-bin")
    examples = keep / "release" / "examples"
    examples.mkdir(parents=True)
    ext = ".exe" if os.name == "nt" else ""
    for name in EXAMPLES:
        exe = target / "release" / "examples" / (name + ext)
        shutil.copy2(exe, examples / exe.name)
    if gui:
        exe = target / "release" / (gui_binary(root) + ext)
        shutil.copy2(exe, keep / "release" / exe.name)
    shutil.rmtree(target)
    return revision, env, hashes, keep


def run_side(root, target, revision, env, raw_dir, gui):
    raw_dir.mkdir()
    metrics, memory = {}, {}
    ext = ".exe" if os.name == "nt" else ""
    for name in EXAMPLES:
        exe = target / "release" / "examples" / (name + ext)
        raw, peak, mode, _ = execute(exe, [], root, env, raw_dir / (name + ".stdout"))
        for key, value in parse(name, raw, revision).items():
            if key in metrics:
                raise ValueError("duplicate metric across examples: " + key)
            metrics[key] = value
        memory[name] = {"bytes": peak, "method": mode}
    if gui:
        # Fresh app data per invocation; no OS cache eviction. A rendered-frame
        # screenshot event is a proxy, not input-ready time or presented FPS.
        profile = raw_dir / "profile"
        profile.mkdir()
        marker = raw_dir / "startup.log"
        exe = target / "release" / (gui_binary(root) + ext)
        _, peak, mode, ms = execute(
            exe, ["--startup-probe", marker], root,
            dict(env, LOCALAPPDATA=str(profile), XDG_DATA_HOME=str(profile)),
            raw_dir / "startup.stdout", timeout=45, marker=marker)
        metrics["startup.rendered_frame_proxy"] = ms
        memory["startup_probe"] = {"bytes": peak, "method": mode}
    return {"metrics_ms": metrics, "peak_memory": memory}


def compare(base, candidate):
    b, c = summary(base), summary(candidate)
    # Use median and agreement across paired runs, not one noisy tail observation.
    count = sum(y - x >= max(ABS_MS, RELATIVE_LIMIT * x)
                for x, y in zip(base, candidate))
    exceeded = c["p50"] - b["p50"] >= max(ABS_MS, RELATIVE_LIMIT * b["p50"])
    consistent = count >= math.ceil(0.7 * len(base))
    status = ("REGRESSION" if exceeded and consistent else
              "INCONCLUSIVE" if exceeded or consistent else "PASS")
    speedup = b["p50"] / c["p50"] if c["p50"] > 0 and b["p50"] > 0 else None
    return {"base": b, "candidate": c, "exceeding_pairs": count, "status": status,
            "speedup_p50": speedup,
            "relative_10x_goal": "UNRESOLVED" if speedup is None else
                                 ("MET" if speedup >= 10 else "NOT_MET"),
            "samples_base": base, "samples_candidate": candidate}


def report_markdown(report):
    lines = ["# NODES paired performance", "", "Status: " + report["status"], "",
             "Baseline: " + report.get("base_sha", "unknown"),
             "Candidate: " + report.get("candidate_sha", "unknown"), "",
             "| Metric | Base p50 ms | Candidate p50 ms | p95 / p99 candidate ms | Speedup | 10x vs base | Gate |",
             "|---|---:|---:|---:|---:|---|---|"]
    for key, row in sorted(report.get("comparison", {}).items()):
        a, b = row["base"], row["candidate"]
        speed = row["speedup_p50"]
        lines.append(f"| {key} | {a['p50']:.4f} | {b['p50']:.4f} | "
                     f"{b['p95']:.4f} / {b['p99']:.4f} | "
                     f"{format(speed, '.2f') if speed is not None else 'N/A'} | {row['relative_10x_goal']} | {row['status']} |")
    lines += ["", "Targets (not proof of physical laptop performance):", "",
              *[f"- {key}: {value}" for key, value in report.get("targets", {}).items()],
              "", "Peak memory: see JSON (separate process high-water observations; not whole-system RAM).",
              "p95/p99 are empirical nearest ranks of per-process observations; low n is coarse.",
              "Graph slider metrics are per-process summary statistics; not pooled raw edits.",
              "No Rhino/Grasshopper performance comparison. Hosted CI is not physical iGPU hardware."]
    if "error" in report:
        lines += ["", "Error: " + report["error"]]
    return "\n".join(lines) + "\n"


def campaign(args):
    base, candidate, output = [x.resolve() for x in (args.base, args.candidate, args.output_dir)]
    if (base == candidate or base.is_relative_to(candidate) or candidate.is_relative_to(base)
            or any(output.is_relative_to(x) or x.is_relative_to(output) for x in (base, candidate))):
        raise ValueError("use separate checkouts and an output directory outside both")
    output.mkdir(parents=True, exist_ok=False)
    report = {"schema_version": SCHEMA, "status": "FAILED", "pairs": [],
              "comparison": {}, "targets": {"startup_1s": "UNMEASURED",
              "presented_60fps": "UNMEASURED", "major_operations_10x": "UNMEASURED"},
              "protocol": {"warmup_pairs": args.warmups, "measured_pairs": args.samples,
                           "order": "alternating AB/BA", "profile": "release --locked",
                           "relative_threshold": RELATIVE_LIMIT, "absolute_ms": ABS_MS,
                           "gui": args.gui}}
    try:
        report["environment"] = metadata(args.machine_class)
        driver = base if (base / "examples/product_perf_fixed.rs").exists() else candidate
        base_target, cand_target = output / "base-target", output / "candidate-target"
        bs, be, bh, base_target = prepare(base, base_target, driver, output, args.gui)
        cs, ce, ch, cand_target = prepare(candidate, cand_target, driver, output, args.gui)
        assert bh == ch
        report.update(base_sha=bs, candidate_sha=cs, fixture_sha256=bh,
                      collector_sha256=digest(Path(__file__)),
                      binary_sha256={
                          side: {str(p.relative_to(target)): digest(p)
                                 for p in sorted(target.rglob("*")) if p.is_file()}
                          for side, target in (("base", base_target), ("candidate", cand_target))})
        for i in range(args.warmups + args.samples):
            pair = {}
            order = ("base", "candidate") if i % 2 == 0 else ("candidate", "base")
            for side in order:
                root, target, sha, env = ((base, base_target, bs, be) if side == "base"
                                          else (candidate, cand_target, cs, ce))
                pair[side] = run_side(root, target, sha, env,
                                      output / f"run-{i:03}-{side}", args.gui)
            if i >= args.warmups:
                report["pairs"].append(pair)
        pairs = report["pairs"]
        keys = set(pairs[0]["base"]["metrics_ms"])
        if not keys or any(set(p[side]["metrics_ms"]) != keys for p in pairs
                           for side in ("base", "candidate")):
            raise ValueError("missing or changed metric set")
        for key in sorted(keys):
            report["comparison"][key] = compare(
                [p["base"]["metrics_ms"][key] for p in pairs],
                [p["candidate"]["metrics_ms"][key] for p in pairs])
        report["memory_summary"] = {}
        for key in pairs[0]["base"]["peak_memory"]:
            sides = {}
            for side in ("base", "candidate"):
                entries = [p[side]["peak_memory"][key] for p in pairs]
                methods = {e["method"] for e in entries}
                vals = [e["bytes"] for e in entries]
                sides[side] = {"method": next(iter(methods)) if len(methods) == 1 else "mixed",
                               "summary_bytes": summary(vals) if all(v is not None for v in vals)
                               else None}
            report["memory_summary"][key] = sides
        if args.gui:
            proxy = report["comparison"]["startup.rendered_frame_proxy"]["candidate"]["p95"]
            report["targets"]["startup_1s"] = ("rendered-frame proxy p95 <= 1000 ms"
                                               if proxy <= 1000 else "rendered-frame proxy p95 > 1000 ms")
        report["targets"]["major_operations_10x"] = (
            "per-case p50 speedups in table relative to this baseline; "
            "10x roadmap goal requires a fixed historical baseline and physical-machine campaign")
        states = {v["status"] for v in report["comparison"].values()}
        report["status"] = ("REGRESSION" if "REGRESSION" in states else
                            "INCONCLUSIVE" if "INCONCLUSIVE" in states else "PASS")
    except Exception as exc:
        report["error"] = f"{type(exc).__name__}: {exc}"
        print(report["error"], file=sys.stderr)
    finally:
        (output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False), encoding="utf-8")
        (output / "report.md").write_text(report_markdown(report), encoding="utf-8")
    return 0 if report["status"] == "PASS" else 1


def ui_report(args):
    # Existing UI instrumentation is CPU callback wall time, not presented frames.
    data = json.loads(args.profile.read_text(encoding="utf-8-sig"))
    if data.get("schema") != 1:
        raise ValueError("unsupported UI profile schema")
    fields = ("app_update", "event_bearing_app_update", "update_start_interval_including_idle")
    result = {"source_profile": str(args.profile), "sha256": digest(args.profile),
              "source_revision_declared": args.revision, "scenario_declared": args.scenario,
              "environment": metadata(args.machine_class), "metrics": {},
              "startup_target": "UNMEASURED: first update is not a rendered/input-ready frame",
              "presented_fps_target": "UNMEASURED"}
    for field in fields:
        row = data[field]
        n = row["sampled"]
        if not isinstance(n, int) or n < 0:
            raise ValueError("invalid UI sample count")
        if n:
            values = [positive(row[k]) for k in ("p50_ms", "p95_ms", "p99_ms")]
            if values != sorted(values):
                raise ValueError("non-monotonic UI percentiles")
        result["metrics"][field] = row
    if args.present_csv:
        # PresentMon legacy CSV: explicitly use displayed intervals, not present submissions.
        # Caller must isolate a single capture, process and active scenario.
        with args.present_csv.open(encoding="utf-8-sig", newline="") as handle:
            rows = [r for r in csv.DictReader(handle)
                    if r.get("Application", "").lower() in ("nodes3d.exe", "nodes.exe")]
        if not rows or len({r.get("ProcessID") for r in rows}) != 1 or not rows[0].get("ProcessID"):
            raise ValueError("expected one NODES3D.exe process in PresentMon capture")
        vals = []
        for row in rows:
            val = row.get("MsBetweenDisplayChange")
            if val in ("", None, "NA", "N/A", "0", "0.000000"):
                continue
            ms = positive(float(val))
            if ms > 0:
                vals.append(ms)
        if len(vals) < 100:
            raise ValueError("need >=100 positive displayed intervals")
        s = summary(vals)
        result["display_intervals"] = {"ms": s, "displayed_interval_count": len(vals),
                                       "excluded_rows": len(rows) - len(vals),
                                       "capture_sha256": digest(args.present_csv)}
        result["presented_fps_target"] = (
            "p95 displayed interval <= 1000/60 ms" if s["p95"] <= 1000 / 60
            else "p95 displayed interval > 1000/60 ms")
    with args.output.open("x", encoding="utf-8") as handle:
        json.dump(result, handle, indent=2, allow_nan=False)
    return 0


def self_test():
    assert summary([1, 2, 3, 4])["p99"] == 4
    assert summary([1, 2, 3, 4])["p50"] == 2
    assert compare([10] * 7, [13] * 7)["status"] == "REGRESSION"
    assert compare([10] * 7, [10, 10, 10, 10, 10, 10, 100])["status"] == "PASS"
    assert compare([0.1] * 7, [0.2] * 7)["status"] == "PASS"
    assert compare([10] * 7, [13, 13, 13, 13, 10, 10, 10])["status"] == "INCONCLUSIVE"
    assert compare([10] * 7, [1] * 7)["relative_10x_goal"] == "MET"
    assert compare([0] * 7, [0] * 7)["relative_10x_goal"] == "UNRESOLVED"
    raw_mesh = "\n".join(f"vertices={i},faces={i},summary_ms=1.0,loops_ms=2.0" for i in (10, 20, 30))
    assert len(parse("mesh_topology_benchmark", raw_mesh, "unused")) == 6
    try:
        parse("mesh_topology_benchmark", raw_mesh + "\ninvalid", "unused")
    except ValueError:
        pass
    else:
        raise AssertionError("invalid mesh report accepted")
    for invalid in (float("nan"), float("inf"), -1, True):
        try:
            positive(invalid)
        except ValueError:
            continue
        raise AssertionError("invalid metric accepted")
    print("product performance collector self-test passed (synthetic inputs only)")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    sub.add_parser("self-test")
    run = sub.add_parser("compare")
    run.add_argument("--base", type=Path, required=True)
    run.add_argument("--candidate", type=Path, required=True)
    run.add_argument("--output-dir", type=Path, required=True)
    run.add_argument("--samples", type=int, default=7)
    run.add_argument("--warmups", type=int, default=1)
    run.add_argument("--gui", action="store_true")
    run.add_argument("--machine-class", default="unspecified")
    ui = sub.add_parser("ui")
    ui.add_argument("--profile", type=Path, required=True)
    ui.add_argument("--revision", required=True)
    ui.add_argument("--scenario", required=True)
    ui.add_argument("--output", type=Path, required=True)
    ui.add_argument("--present-csv", type=Path)
    ui.add_argument("--machine-class", default="unspecified")
    args = parser.parse_args()
    if args.mode == "self-test":
        return self_test()
    if args.mode == "ui":
        return ui_report(args)
    if not 5 <= args.samples <= 200 or not 1 <= args.warmups <= 10:
        parser.error("samples must be 5..200; warmups 1..10")
    return campaign(args)


if __name__ == "__main__":
    sys.exit(main())
