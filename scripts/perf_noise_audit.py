#!/usr/bin/env python3
"""Calibrate shared-runner noise using stock NODES probes; no new workloads."""
import argparse
import datetime
import hashlib
import json
import math
import os
import platform
import re
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from compare_engine_perf import parse as parse_engine

SOURCES = {
    "evaluation": "tests/engine_perf_tests.rs",
    "coverage": "examples/coverage_perf.rs",
    "geometry": "examples/geometry_numeric_benchmark.rs",
    "memory": "examples/feather_memory_benchmark.rs",
    "ui": "src/viewport_cache_tests.rs",
    "startup": "src/startup.rs",
}
RELATIVE = 0.25  # provisional, not a measured noise floor
FLOORS = {"ms": 0.5, "us": 0.5, "KiB": 1024.0}


def number(value):
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError(f"invalid nonnegative measurement: {value!r}")
    return float(value)


def median(values):
    return statistics.median([number(v) for v in values])


def classify(aa, ab, unit):
    """AA is same executable/process protocol, AB is optional paired comparison."""
    if len(aa) < 7 or len(aa) % 2 == 0 or (ab is not None and len(ab) != len(aa)):
        raise ValueError("odd number of at least seven complete pairs required")
    a, a2 = ([number(p[i]) for p in aa] for i in range(2))
    center = median(a + a2)
    threshold = max(FLOORS[unit], RELATIVE * center)
    noise = [abs(x - y) for x, y in zip(a, a2)]
    noisy_pairs = sum(x >= threshold for x in noise)
    noisy = noisy_pairs >= 2
    result = {
        "unit": unit, "aa_pairs": aa, "aa_median": center,
        "aa_absolute_difference_median": median(noise),
        "aa_absolute_difference_max": max(noise),
        "threshold": threshold, "aa_noisy_pairs": noisy_pairs,
        "status": "inconclusive_noise" if noisy else "calibrated",
    }
    if ab is None:
        return result
    b, c = ([number(p[i]) for p in ab] for i in range(2))
    # A common threshold from A/A, never silently increased by a slow candidate.
    mb, mc = median(b), median(c)
    delta = mc - mb
    # A/A is interleaved with AB but a systematic baseline drift is still possible.
    drift = abs(mb - center) >= threshold
    exceeding = sum(y - x >= threshold for x, y in zip(b, c))
    agreement = math.ceil(len(ab) * 0.70)
    large = delta >= threshold
    status = ("inconclusive_noise" if noisy or drift else
              "regression" if large and exceeding >= agreement else
              "inconclusive_pairs" if large or exceeding >= agreement else
              "no_detected_regression")
    result.update(ab_pairs=ab, base_median=mb, candidate_median=mc,
                  median_delta=delta, exceeding_pairs=exceeding,
                  required_agreement=agreement, baseline_drift=drift, status=status)
    return result


def sha256(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def run(args, cwd, env=None, log=None, timeout=1800):
    p = subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, timeout=timeout, check=False)
    if log is not None:
        log.with_suffix(".stdout").write_bytes(p.stdout)
        log.with_suffix(".stderr").write_bytes(p.stderr)
    if p.returncode:
        raise RuntimeError(f"command failed {p.returncode}: {args}")
    return p.stdout.decode("utf-8", errors="strict")


def git(root, *args):
    return run(["git", *args], root).strip()


def checkout(root, probe):
    root = root.resolve(strict=True)
    if Path(git(root, "rev-parse", "--show-toplevel")).resolve() != root:
        raise ValueError("checkout must be repository root")
    if git(root, "status", "--porcelain"):
        raise ValueError("checkout must be clean, including untracked files")
    sha = git(root, "rev-parse", "HEAD")
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("expected full commit SHA")
    source = root / SOURCES[probe]
    return {"sha": sha, "fixture_source_sha256": sha256(source),
            "cargo_toml_sha256": sha256(root / "Cargo.toml"),
            "cargo_lock_sha256": sha256(root / "Cargo.lock")}


def metrics(probe, raw, sha):
    values = {}
    fixture = {}
    unit = "ms"
    if probe == "evaluation":
        values = parse_engine(raw)
        fixture = {"metric_keys": sorted(values)}
    elif probe == "coverage":
        data = json.loads(raw)
        if (data["status"] != "MEASURED" or data["source_revision"] != sha
                or data["workload_schema_version"] != 2):
            raise ValueError("coverage report failed or wrong schema/revision")
        counts = []
        for s in data["samples"]:
            n = s["requested_nodes"]
            if s["status"] != "MEASURED" or s["warm_cache_hits"] != n or n in counts:
                raise ValueError("coverage invariant/duplicate")
            counts.append(n)
            for key in ("cold_evaluate_ms", "warm_evaluate_ms", "slider_p50_ms"):
                values[f"chain.{n}.{key}"] = s[key]
        if not counts:
            raise ValueError("no coverage samples")
        fixture = {"chain_counts": counts, "max_nodes": data["max_nodes"],
                   "slider_samples": [s["slider_samples"] for s in data["samples"]]}
    elif probe == "geometry":
        data = json.loads(raw)
        if data["status"] != "MEASURED" or data["source_revision"] != sha or data["schema_version"] != 1:
            raise ValueError("geometry report failed or wrong schema/revision")
        unit = "us"
        for s in data["results"]:
            n = s["name"]
            if s["status"] != "MEASURED" or n in values:
                raise ValueError("geometry invariant/duplicate")
            samples = s["samples_us_per_operation"]
            if len(samples) != s["sample_count"] or not samples:
                raise ValueError("geometry sample count")
            values[n] = median(samples)
            fixture[n] = {k: s[k] for k in ("input", "oracle", "expected",
                          "absolute_tolerance", "warmup_operations", "sample_count",
                          "operations_per_sample")}
    elif probe == "ui":
        for line in raw.splitlines():
            if '"scenario"' not in line or "{" not in line:
                continue
            s = json.loads(line[line.index("{"):])
            n = str(s["segments"])
            if (n in fixture or not s["mesh_arc_identity_verified"]
                    or s["scenario"] != "sphere_midpoint_subdivision_and_unconnected_number"):
                raise ValueError("UI fixture invariant/duplicate")
            fixture[n] = {k: s[k] for k in ("scenario", "segments", "vertices",
                           "triangles", "cycles", "screen_points", "mode", "accurate_depth")}
            for key in ("pending_ms", "completed_ms"):
                if len(s[key]) != s["cycles"] or s["cycles"] != 7:
                    raise ValueError("UI sample count")
                values[f"{n}.{key}"] = median(s[key])
        if set(fixture) != {"24", "192"}:
            raise ValueError("incomplete UI fixture")
    else:
        raise ValueError("not a text probe")
    if not values:
        raise ValueError("missing metrics")
    return {k: number(v) for k, v in values.items()}, fixture, unit


def environment():
    cpu = os.environ.get("PROCESSOR_IDENTIFIER") or platform.processor()
    if Path("/proc/cpuinfo").is_file():
        for line in Path("/proc/cpuinfo").read_text(errors="replace").splitlines():
            if line.startswith("model name"):
                cpu = line.partition(":")[2].strip()
                break
    return {"platform": platform.platform(), "machine": platform.machine(),
            "cpu": cpu or None, "logical_cpus": os.cpu_count(),
            "affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
            "runner": {k: os.environ.get(k) for k in
                       ("RUNNER_OS", "RUNNER_ARCH", "ImageOS", "ImageVersion",
                        "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT")},
            "build_env": {k: os.environ.get(k) for k in
                          ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTUP_TOOLCHAIN",
                           "CARGO_BUILD_TARGET", "RAYON_NUM_THREADS")}}


def prepare(root, target, probe, meta, out):
    env = os.environ.copy()
    env.update(CARGO_TARGET_DIR=str(target), CARGO_INCREMENTAL="0",
               CARGO_BUILD_JOBS="2", CARGO_TERM_COLOR="never",
               NODES_SOURCE_SHA=meta["sha"],
               NODES_RUSTC_VERSION=run(["rustc", "-vV"], root).strip())
    # A target override can change binary paths or the runtime environment.
    if env.get("CARGO_BUILD_TARGET"):
        raise ValueError("unset CARGO_BUILD_TARGET for stock host probes")
    meta["rustc"] = env["NODES_RUSTC_VERSION"]
    meta["cargo"] = run(["cargo", "--version"], root).strip()
    suffix = ".exe" if os.name == "nt" else ""
    if probe in ("evaluation", "ui"):
        command = (["cargo", "test", "--locked", "--test", "engine_perf_tests"]
                   if probe == "evaluation" else
                   ["cargo", "test", "--locked", "--bin", "NODES"])
        run(command + ["--no-run"], root, env, out / "build")
        command += (["--", "--nocapture", "--test-threads=1"] if probe == "evaluation"
                    else ["benchmark_pending_preview", "--", "--ignored",
                          "--nocapture", "--test-threads=1"])
    else:
        example = {"coverage": "coverage_perf", "geometry": "geometry_numeric_benchmark",
                   "memory": "feather_memory_benchmark"}.get(probe)
        flags = ["--example", example] if example else ["--bin", "NODES"]
        run(["cargo", "build", "--release", "--locked", *flags], root, env, out / "build")
        binary = (target / "release" / "examples" / (example + suffix) if example
                  else target / "release" / ("NODES" + suffix))
        meta["binary_sha256"] = sha256(binary)
        command = [str(binary)]
    meta["profile"] = "cargo test" if probe in ("evaluation", "ui") else "cargo release"
    meta["command"] = command
    return command, env


def measure(root, command, env, probe, sha, out, software):
    # Each invocation uses fresh process and isolated application profile.
    out.mkdir()
    env = dict(env, LOCALAPPDATA=str(out), XDG_DATA_HOME=str(out))
    log = out / "run"
    if probe == "memory":
        if platform.system() != "Linux" or not Path("/usr/bin/time").is_file():
            raise ValueError("stock peak RSS adapter requires Linux GNU time")
        raw = run(["/usr/bin/time", "-f", "%M", "-o", str(out / "rss.txt"), *command],
                  root, env, log)
        match = re.search(r"iterations=1000 items=16384 checksum=([0-9.eE+-]+) elapsed_ms=", raw)
        if match is None or float(match[1]) != 16383000:
            raise ValueError("memory fixture checksum mismatch")
        return {"process_peak_rss": number(int((out / "rss.txt").read_text().strip()))}, {
            "iterations": 1000, "items": 16384, "checksum": 16383000}, "KiB"
    if probe == "startup":
        marker = out / "startup.log"
        args = [*command, "--startup-probe", str(marker)]
        if software:
            args.append("--software-rendering")
        # The stock marker verifies a nonuniform screenshot. The external time
        # includes process exit/close, not first input-ready or cold boot latency.
        started = time.perf_counter()
        run(args, root, env, log, timeout=40)
        elapsed = (time.perf_counter() - started) * 1000
        if marker.read_text(encoding="utf-8").splitlines().count("frame-rendered") != 1:
            raise ValueError("startup rendered-frame marker missing/duplicated")
        return {"verified_probe_exit": number(elapsed)}, {"software": software,
                "compact": True, "scope": "spawn to verified probe exit"}, "ms"
    return metrics(probe, run(command, root, env, log), sha)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base", type=Path, required=True)
    p.add_argument("--candidate", type=Path)
    p.add_argument("--probe", choices=SOURCES, required=True)
    p.add_argument("--pairs", type=int, default=7)
    p.add_argument("--warmups", type=int, default=1)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--environment-label", required=True)
    p.add_argument("--software-rendering", action="store_true")
    args = p.parse_args()
    if not 7 <= args.pairs <= 31 or args.pairs % 2 != 1 or not 1 <= args.warmups <= 5:
        p.error("pairs: odd 7..31; warmups: 1..5")
    base = args.base.resolve()
    candidate = args.candidate.resolve() if args.candidate else None
    output = args.output.resolve()
    if candidate == base:
        p.error("use separate checkouts or omit candidate for A/A")
    if any(output == root or root in output.parents for root in (base, candidate) if root):
        p.error("output must be outside source checkouts")
    if args.software_rendering and args.probe != "startup":
        p.error("software rendering flag only applies to startup")
    output.mkdir(parents=True, exist_ok=False)
    report = {"schema": 1, "status": "unmeasured", "probe": args.probe,
              "environment": environment(), "environment_label": args.environment_label,
              "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
              "pairs": args.pairs, "warmups_per_lane": args.warmups,
              "relative_threshold": RELATIVE, "absolute_floors": FLOORS, "runs": []}
    try:
        roots = {"A": base}
        if candidate:
            roots["B"] = candidate
        meta = {k: checkout(root, args.probe) for k, root in roots.items()}
        report["revisions"] = meta
        if candidate and meta["A"]["fixture_source_sha256"] != meta["B"]["fixture_source_sha256"]:
            raise ValueError("fixture source changed; not comparable")
        if args.probe == "memory" and platform.system() != "Linux":
            raise ValueError("Windows memory adapter unavailable; unmeasured")
        with tempfile.TemporaryDirectory(prefix="nodes-perf-aa-") as temp:
            target = Path(temp)
            commands = {}
            for lane, root in roots.items():
                folder = output / lane
                folder.mkdir()
                commands[lane] = prepare(root, target / lane, args.probe, meta[lane], folder)
            if candidate and any(meta["A"][k] != meta["B"][k] for k in ("rustc", "cargo", "profile")):
                raise ValueError("compiler/profile mismatch")
            signature = None

            def take(lane, phase):
                nonlocal signature
                command, env = commands[lane]
                folder = output / f"run-{len(report['runs']):03d}-{phase}-{lane}"
                row = {"lane": lane, "phase": phase, "evidence_dir": folder.name,
                       "sha": meta[lane]["sha"]}
                report["runs"].append(row)
                vals, fixture, unit = measure(roots[lane], command, env, args.probe,
                                              meta[lane]["sha"], folder, args.software_rendering)
                row.update(metrics=vals, unit=unit, fixture=fixture)
                current = (fixture, unit, sorted(vals))
                if signature is None:
                    signature = current
                if current != signature:
                    raise ValueError("fixture, unit or metric set changed")
                return vals

            for _ in range(args.warmups):
                for lane in roots:
                    take(lane, "warmup")
            aa, ab = [], []
            for i in range(args.pairs):
                # Alternate block order AND A/B order; AA uses the same binary.
                if candidate and i % 2:
                    y, x = take("B", "ab"), take("A", "ab")
                    ab.append((x, y))
                aa.append((take("A", "aa"), take("A", "aa")))
                if candidate and not i % 2:
                    ab.append((take("A", "ab"), take("B", "ab")))
            for lane, root in roots.items():
                if checkout(root, args.probe)["sha"] != meta[lane]["sha"]:
                    raise ValueError("checkout revision changed during measurement")
            unit = signature[1]
            report["metrics"] = {
                key: classify([[x[key], y[key]] for x, y in aa],
                              [[x[key], y[key]] for x, y in ab] if candidate else None, unit)
                for key in signature[2]
            }
        statuses = {row["status"] for row in report["metrics"].values()}
        report["status"] = ("regression" if "regression" in statuses else
                            "inconclusive" if any(s.startswith("inconclusive") for s in statuses)
                            else "no_detected_regression" if candidate else "calibrated")
        return {"regression": 1, "inconclusive": 2}.get(report["status"], 0)
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, subprocess.SubprocessError) as e:
        report["status"] = "invalid_or_unmeasured"
        report["error"] = str(e)
        return 3
    finally:
        (output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n",
                                           encoding="utf-8")
        print(report["status"], output / "report.json")


if __name__ == "__main__":
    raise SystemExit(main())
