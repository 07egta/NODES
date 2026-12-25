#!/usr/bin/env python3
"""Compare the existing coverage_perf workload and optional real desktop evidence.

Development-only; no changes to the Rust workload or production code.
"""
import argparse
import csv
import hashlib
import json
import math
import os
import platform
import re
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

SCALES = (100, 1000, 10000)
N = 7
FIXTURE = "examples/coverage_perf.rs"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def command(args, cwd, env=None, timeout=3600):
    return subprocess.run(args, cwd=cwd, env=env, check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, encoding="utf-8", errors="replace",
                          timeout=timeout).stdout.strip()


def number(value):
    require(type(value) in (float, int) and math.isfinite(value)
            and value > 0, f"invalid positive measurement: {value!r}")
    return value


def percentile(values, fraction):
    require(bool(values), "empty samples")
    return sorted(values)[math.ceil(len(values) * fraction) - 1]


def summary(values):
    return {f"p{p}": percentile(values, p / 100) for p in (50, 95, 99)}


def paired(base, candidate, absolute, relative):
    require(len(base) == len(candidate) == N, "incomplete pairs")
    for x in base + candidate:
        number(x)
    b, c = statistics.median(base), statistics.median(candidate)
    exceeded = sum(y - x > max(absolute, relative * x)
                   for x, y in zip(base, candidate))
    median_exceeded = c - b > max(absolute, relative * b)
    status = ("REGRESSION" if median_exceeded and exceeded >= 5 else
              "INCONCLUSIVE" if median_exceeded or exceeded >= 5 else "PASS")
    return {"base": summary(base), "candidate": summary(candidate),
            "base_raw": base, "candidate_raw": candidate,
            "candidate_over_base_p50": c / b,
            "exceeding_pairs": exceeded, "status": status}


def extract(raw, sha):
    require(raw["status"] == "MEASURED" and raw["workload_schema_version"] == 2,
            "failed or incompatible workload")
    scope = raw["build_scope"]
    require(raw["source_revision"] == scope["runtime_source_revision"] ==
            scope["compiled_source_revision"] == sha, "revision mismatch")
    require(scope["debug_assertions"] is False, "expected release build")
    rows = raw["samples"]
    require(all(row["status"] == "MEASURED" for row in rows), "rejected graph")
    metrics = {}
    for count in SCALES:
        matches = [row for row in rows if row["requested_nodes"] == count]
        # A future MAX_NODES equal to a fixed scale must not silently duplicate it.
        require(len(matches) == 1, f"missing/duplicate graph {count}")
        row = matches[0]
        require(row["warm_cache_hits"] == count and row["slider_samples"] == 50,
                "cache or sample contract changed")
        for key in ("cold_evaluate_ms", "warm_evaluate_ms",
                    "slider_p50_ms", "slider_p95_ms", "slider_max_ms"):
            metrics[f"graph.{count}.{key}"] = number(row[key])
    workloads = raw["additional_workloads"]
    for name in ("data_tree", "mesh", "native_project"):
        require(workloads[name]["status"] == "MEASURED", f"failed {name}")
    project = workloads["native_project"]
    require(project["graph_nodes"] == 2000 and project["graph_edges"] == 1999,
            "project fixture changed")
    for key in ("serialize_pretty_ms", "decode_validate_ms", "save_new_file_ms",
                "load_new_file_ms", "overwrite_file_ms", "load_overwritten_file_ms"):
        metrics[f"project.2000.{key}"] = number(project[key])
    for name, keys in {
        "data_tree": ("flatten_ms", "graft_ms", "transpose_ms", "unflatten_ms"),
        "mesh": ("topology_audit_ms", "area_center_ms", "subdivide_ms"),
    }.items():
        for key in keys:
            metrics[f"{name}.{key}"] = number(workloads[name][key])
    return metrics


def worker(binary):
    # This worker is a fresh process and has exactly one child: the benchmark.
    # RUSAGE_CHILDREN on Linux therefore excludes Cargo/build and prior samples.
    raw = json.loads(command([binary], Path.cwd(), timeout=300))
    peak = None
    method = None
    if sys.platform.startswith("linux"):
        import resource
        peak = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss * 1024
        number(peak)
        method = "linux_child_ru_maxrss_bytes"
    print(json.dumps({"raw": raw, "peak_rss_bytes": peak,
                      "memory_method": method}, allow_nan=False))


def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def build(root, target, with_startup):
    sha = command(["git", "rev-parse", "HEAD"], root)
    require(re.fullmatch(r"[0-9a-f]{40}", sha), "invalid revision")
    require(not command(["git", "status", "--porcelain"], root),
            f"checkout must be clean: {root}")
    rustc = command(["rustc", "--version", "--verbose"], root)
    env = dict(os.environ, CARGO_TARGET_DIR=str(target),
               NODES_SOURCE_SHA=sha, NODES_RUSTC_VERSION=rustc)
    args = ["cargo", "build", "--release", "--locked", "--example", "coverage_perf"]
    if with_startup:
        args += ["--bin", gui_binary(root)]
    command(args, root, env)
    suffix = ".exe" if os.name == "nt" else ""
    binary = target / "release" / "examples" / ("coverage_perf" + suffix)
    app = target / "release" / (gui_binary(root) + suffix)
    metadata = {"sha": sha, "fixture_sha256": digest(root / FIXTURE),
                "lock_sha256": digest(root / "Cargo.lock"),
                "binary_sha256": digest(binary), "rustc": rustc,
                "command": args, "profile": "release",
                "app_sha256": digest(app) if with_startup else None}
    return metadata, env, binary, app


def measure(root, built):
    metadata, env, binary, _ = built
    result = json.loads(command([sys.executable, str(Path(__file__).resolve()),
                                 "--worker", str(binary)], root, env, timeout=320))
    result["metrics"] = extract(result["raw"], metadata["sha"])
    return result


def startup(app, root, env):
    # Screenshot-verified marker, not proof of input-ready normal desktop.
    with tempfile.TemporaryDirectory(prefix="nodes-startup-") as tmp:
        marker = Path(tmp) / "probe.txt"
        started = time.perf_counter()
        with subprocess.Popen([str(app), "--startup-probe", str(marker)], cwd=root,
                              env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as proc:
            observed = None
            try:
                while time.perf_counter() - started < 60:
                    if marker.exists():
                        lines = marker.read_text(encoding="utf-8").splitlines()
                        if "frame-rendered" in lines:
                            observed = (time.perf_counter() - started) * 1000
                            break
                    if proc.poll() is not None:
                        break
                    time.sleep(0.005)
                require(observed is not None, "no verified startup marker")
                require(proc.wait(timeout=15) == 0, "startup probe failed")
                return {"ms": number(observed),
                        "marker": marker.read_text(encoding="utf-8")}
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


def presentmon(path, pid, swapchain):
    values = []
    with path.open(encoding="utf-8-sig", newline="") as f:
        rows = csv.DictReader(f)
        require(set(("Application", "ProcessID", "SwapChainAddress",
                     "MsBetweenDisplayChange")) <= set(rows.fieldnames or ()),
                "legacy PresentMon display interval columns required")
        for row in rows:
            if row["ProcessID"] != str(pid) or row["SwapChainAddress"] != swapchain:
                continue
            require(row["Application"].replace("\\", "/").split("/")[-1].lower()
                    in ("nodes3d.exe", "nodes.exe"), "unexpected process")
            values.append(number(float(row["MsBetweenDisplayChange"])))
    require(len(values) >= 100, "at least 100 positive display intervals per trace")
    return {"sha256": digest(path), "pid": pid, "swapchain": swapchain,
            "interval_ms": values, "interval_quantiles_ms": summary(values),
            "display_fps": 1000 * len(values) / sum(values)}


def gui_evidence(path, base_sha, candidate_sha):
    source = json.loads(path.read_text(encoding="utf-8"))
    require(source["base"]["sha"] == base_sha and
            source["candidate"]["sha"] == candidate_sha, "GUI SHA mismatch")
    require(source["base"]["conditions"] == source["candidate"]["conditions"],
            "GUI conditions differ")
    conditions = source["base"]["conditions"]
    for key in ("machine", "gpu_driver", "os", "power", "resolution",
                "refresh_hz", "dpi", "scenario", "fixture_sha256", "capture_version"):
        require(isinstance(conditions[key], str) and conditions[key].strip(),
                f"missing condition {key}")
    require(re.fullmatch(r"[0-9a-f]{64}", conditions["fixture_sha256"]),
            "invalid fixture hash")
    evidence = {"conditions": conditions, "status": "MEASURED_OPERATOR_CAPTURE"}
    seen = set()
    for side in ("base", "candidate"):
        traces = source[side]["traces"]
        require(len(traces) == N, "seven paired traces per revision required")
        captures = []
        for trace in traces:
            capture = presentmon((path.parent / trace["csv"]).resolve(),
                                 trace["pid"], trace["swapchain"])
            require(capture["sha256"] not in seen, "duplicate trace")
            seen.add(capture["sha256"])
            captures.append(capture)
        evidence[side] = captures
    # Compare per-trace p95 display intervals, not CPU update frequency.
    evidence["comparison"] = paired(
        [x["interval_quantiles_ms"]["p95"] for x in evidence["base"]],
        [x["interval_quantiles_ms"]["p95"] for x in evidence["candidate"]], .5, .25)
    evidence["goal_60fps"] = ("MET_IN_CAPTURED_SCENARIO" if all(
        x["display_fps"] >= 60 and x["interval_quantiles_ms"]["p95"] <= 1000 / 60
        for x in evidence["candidate"]) else "NOT_MET_IN_CAPTURED_SCENARIO")
    return evidence


def compare(args, report):
    roots = [args.base.resolve(), args.candidate.resolve()]
    require(roots[0] != roots[1], "separate checkouts required")
    require(digest(roots[0] / FIXTURE) == digest(roots[1] / FIXTURE),
            "fixture source differs; do not compare unlike workloads")
    require(not args.startup or (os.name == "nt" and args.conditions),
            "startup requires Windows desktop and recorded conditions")
    report.update({"schema": 1, "environment": {
        "platform": platform.platform(), "machine": platform.machine(),
        "processor": platform.processor(), "logical_cpus": os.cpu_count(),
        "operator_conditions": args.conditions or None,
        "rustflags": os.environ.get("RUSTFLAGS"),
        "cargo_encoded_rustflags": os.environ.get("CARGO_ENCODED_RUSTFLAGS")},
        "samples_per_side": N, "order": "AB/BA alternating, one excluded warmup per side",
        "p99_note": "seven outer samples: p99 is a maximum, not stable tail evidence",
        "gui": {"status": "UNMEASURED", "goal_60fps": "UNMEASURED"},
        "startup": {"status": "UNMEASURED", "goal_1s": "UNMEASURED"},
        "cold_os_startup": "UNMEASURED", "grasshopper_oracle": "UNVERIFIED",
        "native_multi_output_e2e": "UNVERIFIED", "100000_nodes": "UNMEASURED"})
    with tempfile.TemporaryDirectory(prefix="nodes-regression-") as directory:
        built = [build(root, Path(directory) / str(i), args.startup)
                 for i, root in enumerate(roots)]
        report["revisions"] = [item[0] for item in built]
        require(built[0][0]["rustc"] == built[1][0]["rustc"], "compiler mismatch")
        for i in range(2):
            measure(roots[i], built[i])
        samples = [[], []]
        report["raw_runs"] = samples
        for pair in range(N):
            for i in ((0, 1) if pair % 2 == 0 else (1, 0)):
                samples[i].append(measure(roots[i], built[i]))
        keys = set(samples[0][0]["metrics"])
        require(all(set(run["metrics"]) == keys for side in samples for run in side),
                "metric set differs")
        metrics = {}
        for key in sorted(keys):
            metrics[key] = paired(*[[run["metrics"][key] for run in side]
                                    for side in samples], .5, .25)
            metrics[key]["speedup_p50"] = 1 / metrics[key]["candidate_over_base_p50"]
            metrics[key]["10x_relative_to_selected_base"] = (
                "MET" if metrics[key]["speedup_p50"] >= 10 else "NOT_MET")
        report["metrics_ms"] = metrics
        if all(run["memory_method"] == "linux_child_ru_maxrss_bytes"
               for side in samples for run in side):
            report["memory"] = paired(*[[run["peak_rss_bytes"] for run in side]
                                        for side in samples], 8 * 1024 * 1024, .20)
            report["memory"]["method"] = "whole coverage_perf process peak RSS, Linux only"
        else:
            report["memory"] = {"status": "UNMEASURED",
                                "reason": "no supported process RSS collector on this OS"}
        if args.startup:
            for i in range(2):
                startup(built[i][3], roots[i], built[i][1])
            launches = [[], []]
            for pair in range(N):
                for i in ((0, 1) if pair % 2 == 0 else (1, 0)):
                    launches[i].append(startup(built[i][3], roots[i], built[i][1]))
            comparison = paired(*[[x["ms"] for x in side] for side in launches], 50, .25)
            report["startup"] = {"status": "MEASURED_PROBE_ONLY", "raw": launches,
                                 "comparison": comparison,
                                 "probe_p95_1s": ("MET" if comparison["candidate"]["p95"]
                                                   <= 1000 else "NOT_MET"),
                                 "goal_1s": "UNMEASURED_NORMAL_INPUT_READY"}
        if args.gui:
            report["gui"] = gui_evidence(args.gui, built[0][0]["sha"], built[1][0]["sha"])
    statuses = [v["status"] for v in report["metrics_ms"].values()]
    statuses += [report["memory"]["status"]]
    for section in ("startup", "gui"):
        if "comparison" in report[section]:
            statuses.append(report[section]["comparison"]["status"])
    report["comparison_status"] = ("REGRESSION" if "REGRESSION" in statuses else
                                   "INCONCLUSIVE" if "INCONCLUSIVE" in statuses else
                                   "PASS_MEASURED_SUBSET_ONLY")
    return 1 if report["comparison_status"] == "REGRESSION" else (
        2 if report["comparison_status"] == "INCONCLUSIVE" else 0)


def self_test():
    sha = "a" * 40
    row = {"status": "MEASURED", "slider_samples": 50,
           "cold_evaluate_ms": 10, "warm_evaluate_ms": 3,
           "slider_p50_ms": 2, "slider_p95_ms": 3, "slider_max_ms": 4}
    raw = {"status": "MEASURED", "workload_schema_version": 2,
           "source_revision": sha,
           "build_scope": {"debug_assertions": False,
                           "runtime_source_revision": sha, "compiled_source_revision": sha},
           "samples": [dict(row, requested_nodes=n, warm_cache_hits=n) for n in SCALES],
           "additional_workloads": {
               "data_tree": dict.fromkeys(("flatten_ms", "graft_ms", "transpose_ms",
                                           "unflatten_ms"), 1),
               "mesh": dict.fromkeys(("topology_audit_ms", "area_center_ms", "subdivide_ms"), 1),
               "native_project": dict.fromkeys(("serialize_pretty_ms", "decode_validate_ms",
                   "save_new_file_ms", "load_new_file_ms", "overwrite_file_ms",
                   "load_overwritten_file_ms"), 1)}}
    for value in raw["additional_workloads"].values():
        value["status"] = "MEASURED"
    raw["additional_workloads"]["native_project"].update(graph_nodes=2000, graph_edges=1999)
    assert len(extract(raw, sha)) == 28
    assert paired([10]*N, [14]*N, .5, .25)["status"] == "REGRESSION"
    assert paired([10]*N, [11]*N, .5, .25)["status"] == "PASS"
    assert paired([10]*N, [14]*4+[10]*3, .5, .25)["status"] == "INCONCLUSIVE"
    for mutate in ("wrong_sha", "missing_graph", "nan", "failed", "wrong_cache"):
        bad = json.loads(json.dumps(raw))
        if mutate == "wrong_sha":
            bad["source_revision"] = "b"*40
        elif mutate == "missing_graph":
            bad["samples"].pop()
        elif mutate == "nan":
            bad["samples"][0]["cold_evaluate_ms"] = float("nan")
        elif mutate == "failed":
            bad["status"] = "FAILED"
        else:
            bad["samples"][0]["warm_cache_hits"] = 0
        try:
            extract(bad, sha)
        except ValueError:
            continue
        raise AssertionError(f"accepted {mutate}")
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "capture.csv"
        header = "Application,ProcessID,SwapChainAddress,MsBetweenDisplayChange\n"
        path.write_text(header + "NODES3D.exe,42,0x1,16\n"*100, encoding="utf-8")
        assert presentmon(path, 42, "0x1")["display_fps"] == 62.5
        path.write_text(header + "NODES3D.exe,42,0x1,0\n"*100, encoding="utf-8")
        try:
            presentmon(path, 42, "0x1")
        except ValueError:
            pass
        else:
            raise AssertionError("accepted zero display interval")
    print("Synthetic contract tests passed; product performance not measured.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--worker")
    parser.add_argument("--base", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--startup", action="store_true")
    parser.add_argument("--conditions")
    parser.add_argument("--gui", type=Path)
    args = parser.parse_args()
    if args.worker:
        worker(args.worker)
        return 0
    if args.self_test:
        self_test()
        return 0
    if not all((args.base, args.candidate, args.output)):
        parser.error("--base, --candidate and --output required")
    report = {}
    with args.output.open("x", encoding="utf-8") as output:
        try:
            code = compare(args, report)
        except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError) as error:
            report["comparison_status"] = "FAILED"
            report["error"] = str(error)
            if isinstance(error, subprocess.CalledProcessError):
                report["stderr"] = (error.stderr or "")[-16000:]
            code = 1
        json.dump(report, output, indent=2, allow_nan=False)
        output.write("\n")
    return code


if __name__ == "__main__":
    raise SystemExit(main())
