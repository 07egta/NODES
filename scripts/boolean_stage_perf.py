#!/usr/bin/env python3
"""Independent Linux Boolean benchmark and optional stack-based profiling."""
import argparse
import collections
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile

CASES = ("overlap", "apart", "touch", "thin", "translated", "contained",
         "sphere_lens", "crossed_cylinders", "compound8", "compound32")
OPS = ("union", "difference", "intersection")
GOOD = {"validated_nonempty", "expected_empty"}
PHASES = {
    "candidate": ("candidate_pairs", "sorted_endpoints", "boxed_triangles", "disjoint_boxes",
                  "built_boxes_clearly_apart", "candidate_reach::Reach::new"),
    "intersection": ("collide_triangles", "collide_seg_triangle", "double_projection",
                     "intersection_curves", "construct_polylines", "IntersectionCurveWithParameters"),
    "classification": ("faces_classification", "inside_shell", "faces_inward"),
    "trim": ("divide_face", "create_parameter_boundary", "surface_trim"),
    "repair": ("::heal::", "heal_build", "heal_prism_result", "edges_evaluate", "heal_body"),
    "tessellation": ("robust_triangulation", "tessellate", "boolean_meshes"),
    "validation": ("boolean_guard::", "::mismatch", "candidate_reach::", "measure_volume"),
    "loop_construction_mixed": ("create_loops_stores", "loops_store::"),
}
MARKER = "boolean_stage_fixture::run_boolean"


def stage(frames):
    """Youngest matching frame wins; only stacks with an observed operation marker."""
    if not any(MARKER in f for f in frames):
        return "outside_or_unattributed"
    for frame in frames:
        for name, tokens in PHASES.items():
            if any(token in frame for token in tokens):
                return name
    return "boolean_other"


def stats(values):
    if not values:
        return None
    ordered = sorted(values)
    return {"n": len(ordered), "p50": ordered[math.ceil(len(ordered) * .5) - 1],
            "p95": ordered[math.ceil(len(ordered) * .95) - 1]}


def summarize(rows, expected):
    counts = collections.Counter(row["status"] for row in rows)
    counts["not_observed"] += expected - len(rows)
    success = [r["wall_ms"] for r in rows if r["status"] in GOOD]
    failed = [r["wall_ms"] for r in rows if r["status"] not in GOOD and "wall_ms" in r]
    return {"planned": expected, "counts": dict(counts),
            "validated_fraction": len(success) / expected,
            "validated_wall_ms": stats(success), "other_wall_ms": stats(failed)}


def perf_summary(raw):
    counts = collections.Counter()
    periods = collections.Counter()
    missing = 0
    for block in re.split(r"\n\s*\n", raw.strip()):
        lines = block.splitlines()
        if not lines or not lines[0].strip() or lines[0].startswith("#"):
            continue
        if "cpu-clock" not in lines[0]:
            continue
        key = stage(lines)
        counts[key] += 1
        m = re.search(r"(\d+)\s+cpu-clock(?:[^:]*):", lines[0])
        if m:
            periods[key] += int(m.group(1))
        else:
            missing += 1
    return {"samples": dict(counts), "period_ns": dict(periods),
            "period_missing_samples": missing,
            "operation_marker_observed": any(k != "outside_or_unattributed" for k in counts)}


def dhat_summary(data):
    frames = data["ftbl"]
    out = collections.defaultdict(lambda: {"allocated_bytes": 0, "bytes_at_global_peak": 0,
                                           "allocation_blocks": 0})
    for point in data["pps"]:
        key = stage([frames[i] for i in point["fs"]])
        row = out[key]
        row["allocated_bytes"] += point.get("tb", 0)
        row["bytes_at_global_peak"] += point.get("gb", 0)
        row["allocation_blocks"] += point.get("tbk", 0)
    return dict(out)


def self_test():
    assert stage(["candidate_pairs", MARKER]) == "candidate"
    assert stage(["double_projection", "divide_face", MARKER]) == "intersection"
    assert stage(["divide_faces", MARKER]) == "trim"
    assert stage(["inside_shell", MARKER]) == "classification"
    assert stage(["heal_build", MARKER]) == "repair"
    assert stage(["candidate_pairs"]) == "outside_or_unattributed"
    assert stage([MARKER]) == "boolean_other"
    assert stats([3, 1, 2]) == {"n": 3, "p50": 2, "p95": 3}
    summary = summarize([{"status": "expected_empty", "wall_ms": 1},
                         {"status": "kernel_error", "wall_ms": 4}], 3)
    assert summary["validated_fraction"] == 1 / 3
    assert summary["counts"]["not_observed"] == 1
    raw = "fixture 1/1 1.0: 2000000 cpu-clock: 0 candidate_pairs\n\t1 " + MARKER
    assert perf_summary(raw)["period_ns"]["candidate"] == 2000000
    d = {"ftbl": ["root", "heal_build", MARKER],
         "pps": [{"fs": [1, 2], "tb": 100, "gb": 20, "tbk": 4}]}
    assert dhat_summary(d)["repair"]["bytes_at_global_peak"] == 20
    print("boolean stage parser self-test passed")


def run(cmd, timeout, env):
    try:
        p = subprocess.run(cmd, text=True, capture_output=True, timeout=timeout, env=env)
        return {"returncode": p.returncode, "stdout": p.stdout, "stderr": p.stderr}
    except (OSError, subprocess.TimeoutExpired) as exc:
        return {"error": str(exc)}


def json_rows(result):
    if result.get("returncode") != 0:
        return []
    try:
        return [json.loads(s) for s in result["stdout"].splitlines() if s.strip()]
    except (ValueError, KeyError):
        return []


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--output", type=Path, default=Path("boolean-stage-results"))
    parser.add_argument("--cases", nargs="+", choices=CASES, default=["overlap", "apart", "touch", "thin", "sphere_lens", "crossed_cylinders"])
    parser.add_argument("--samples", type=int, default=5)
    parser.add_argument("--profile-repeat", type=int, default=3)
    parser.add_argument("--timeout", type=int, default=180)
    parser.add_argument("--mode", choices=["fresh", "reuse"], default="fresh")
    parser.add_argument("--perf", action="store_true")
    parser.add_argument("--dhat", action="store_true")
    parser.add_argument("--threads", type=int, default=1)
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if not args.binary or min(args.samples, args.timeout, args.threads, args.profile_repeat) < 1:
        parser.error("binary and positive samples, timeout, threads and profile-repeat required")
    binary = args.binary.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, RAYON_NUM_THREADS=str(args.threads))
    sha = run(["git", "rev-parse", "HEAD"], 10, env)
    report = {"sha": sha.get("stdout", "").strip() or None,
              "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "platform": platform.platform(), "threads": args.threads, "mode": args.mode,
              "rustc": run(["rustc", "-Vv"], 10, env).get("stdout"),
              "cases": {}}
    for case in args.cases:
        for op in OPS:
            key = f"{case}-{op}"
            print(key, flush=True)
            rows, errors, rss = [], [], []
            # An isolated process for each fresh sample. Reuse is a separate multi-operation
            # process so cache behavior is observable; process RSS then covers all repeats.
            repeats = [1] * args.samples if args.mode == "fresh" else [args.samples]
            for i, n in enumerate(repeats):
                with tempfile.TemporaryDirectory() as tmp:
                    path = Path(tmp) / "rss"
                    cmd = [str(binary), case, op, str(n), args.mode]
                    if Path("/usr/bin/time").exists():
                        cmd = ["/usr/bin/time", "-f", "%M", "-o", str(path), *cmd]
                    result = run(cmd, args.timeout, env)
                    got = json_rows(result)
                    if len(got) == n and all(r.get("case") == case and r.get("operation") == op and
                                             r.get("status") and isinstance(r.get("wall_ms"), (int, float)) and
                                             math.isfinite(r["wall_ms"]) for r in got):
                        rows.extend(got)
                    else:
                        errors.append({"run": i, "planned": n, **result})
                    if path.exists():
                        try:
                            rss.append(int(path.read_text().strip().splitlines()[-1]))
                        except (ValueError, IndexError):
                            pass
            item = {"summary": summarize(rows, args.samples), "rows": rows,
                    "process_peak_rss_kib": stats(rss), "process_rss_samples_kib": rss,
                    "errors": errors}
            cmd = [str(binary), case, op, str(args.profile_repeat), args.mode]
            if args.perf:
                if not shutil.which("perf"):
                    item["perf"] = {"error": "perf unavailable"}
                else:
                    data = output / f"{key}.perf.data"
                    p = run(["perf", "record", "-e", "cpu-clock", "-F", "499", "--call-graph",
                             "dwarf,16384", "-o", str(data), "--", *cmd], args.timeout, env)
                    if p.get("returncode") == 0:
                        raw = run(["perf", "script", "-i", str(data), "-F",
                                   "comm,pid,tid,time,period,event,ip,sym,dso"], args.timeout, env)
                        if raw.get("returncode") == 0:
                            (output / f"{key}.perf.txt").write_text(raw["stdout"])
                            item["perf"] = perf_summary(raw["stdout"])
                            item["perf"]["profile_rows"] = json_rows(p)
                        else:
                            item["perf"] = raw
                    else:
                        item["perf"] = p
            if args.dhat:
                if not shutil.which("valgrind"):
                    item["dhat"] = {"error": "valgrind unavailable"}
                else:
                    data = output / f"{key}.dhat.json"
                    p = run(["valgrind", "--tool=dhat", "--num-callers=40", f"--dhat-out-file={data}", *cmd],
                            args.timeout, env)
                    if p.get("returncode") == 0 and data.exists():
                        try:
                            item["dhat"] = {"stages": dhat_summary(json.loads(data.read_text())),
                                            "profile_rows": json_rows(p)}
                        except (ValueError, KeyError, IndexError) as exc:
                            item["dhat"] = {"error": str(exc)}
                    else:
                        item["dhat"] = p
            report["cases"][key] = item
            (output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
