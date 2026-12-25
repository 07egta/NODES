#!/usr/bin/env python3
"""Compare the existing stock CPU preview benchmark, not displayed FPS."""
import argparse
import hashlib
import json
import math
import os
import platform
import re
import statistics as stats
import subprocess
import tempfile
import tomllib
from pathlib import Path

FIXTURES = ("src/stock_preview_bench_tests.rs", "examples/01.morph",
            "examples/02.morph", "examples/05.morph")
EDITS = {"01.morph": (0, "height", 112.), "02.morph": (1, "x", 75.),
         "05.morph": (2, "amplitude", 25.)}
METRICS = {"eval_ms": "eval_median_ms", "completed_frame_ms": "completed_frame_median_ms",
           "paired_total_ms": "paired_total_proxy_median_ms"}
CHECKS = ("edit_node_recomputed_every_timed_iteration", "terminal_changed_every_timed_iteration",
          "latest_evaluation_adopted", "completed_frame_triangles_match")
PAIRS = 7


def require(condition, message):
    if not condition:
        raise ValueError(message)


def number(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def parse(log):
    header, rows = [], {}
    require(re.search(r"test result: ok\. 1 passed; 0 failed;", log), "benchmark did not pass exactly once")
    for line in log.splitlines():
        if "{" not in line:
            continue
        row = json.loads(line[line.index("{"):])
        if row.get("benchmark") == "stock_preview_latency":
            header.append(row)
            continue
        require(row.get("scenario") == "stock_morph_edit_to_completed_cpu_preview", "unexpected record")
        name = row["path"]
        require(name in EDITS and name not in rows, "unknown or duplicate fixture")
        require((row["edit_node"], row["parameter"], row["edited"]) == EDITS[name], "edit mismatch")
        require(type(row["baseline"]) in (int, float) and math.isfinite(row["baseline"]), "invalid baseline")
        require(all(type(row[k]) is int and row[k] >= 0 for k in ("terminal", "vertices", "triangles")), "invalid mesh metadata")
        require(row["cycles"] == 8 and all(row[k] is True for k in CHECKS), "invalid cycle or correctness receipt")
        require(all(row[k] == [] for k in ("phases_ms", "frame_digests", "report_digests")), "instrumented run")
        for key, reported in METRICS.items():
            values = row[key]
            require(isinstance(values, list) and len(values) == 8 and all(map(number, values)), "invalid raw samples")
            require(number(row[reported]) and math.isclose(stats.median(values), row[reported], abs_tol=1e-9), "incorrect median")
        require(all(math.isclose(a + b, c, abs_tol=1e-9) for a, b, c in zip(
            row["eval_ms"], row["completed_frame_ms"], row["paired_total_ms"])), "incorrect paired sum")
        rows[name] = row
    require(len(header) == 1 and set(rows) == set(EDITS), "missing header or fixtures")
    h = header[0]
    require(h["profile"] == "release" and h["examples"] == 3 and h["iterations_per_example"] == 8, "wrong benchmark profile")
    require(type(h["available_parallelism"]) is int and h["available_parallelism"] > 0, "unknown parallelism")
    return {"header": h, "rows": rows}


def signature(run):
    return (run["header"], {name: {k: row[k] for k in ("path", "edit_node", "parameter", "baseline", "edited", "terminal", "vertices", "triangles", "cycles")} for name, row in run["rows"].items()})


def classify(base, candidate):
    require(len(base) == len(candidate) == PAIRS and all(map(number, base + candidate)), "incomplete pairs")
    b, c = stats.median(base), stats.median(candidate)
    def noisy(xs, med):
        return med <= 0 or stats.median(abs(x - med) for x in xs) > 0.15 * med
    exceed = sum(y - x >= max(.5, .25 * x) for x, y in zip(base, candidate))
    median_exceeds = c - b >= max(.5, .25 * b)
    status = ("inconclusive" if noisy(base, b) or noisy(candidate, c) else
              "regression" if median_exceeds and exceed >= 5 else
              "inconclusive" if median_exceeds or exceed >= 5 else "no_regression_detected")
    return {"base_ms": base, "candidate_ms": candidate, "base_median_ms": b,
            "candidate_median_ms": c, "exceeding_pairs": exceed, "status": status}


def command(args, cwd, env=None, log=None, timeout=3600):
    result = subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                            errors="replace", timeout=timeout)
    if log is not None:
        log.write_text(result.stdout, encoding="utf-8")
    require(result.returncode == 0, f"command failed ({result.returncode}): {args}")
    return result.stdout


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def identity(root, expected):
    require(re.fullmatch(r"[0-9a-f]{40}", expected), "full lowercase SHA required")
    require(command(["git", "rev-parse", "HEAD"], root).strip() == expected, "wrong checkout SHA")
    require(not command(["git", "status", "--porcelain"], root).strip(), "dirty checkout")
    return {"sha": expected, "fixtures": {p: digest(root / p) for p in FIXTURES},
            "rustc": command(["rustc", "-Vv"], root).strip(), "cargo": command(["cargo", "-V"], root).strip()}


def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def build(root, env, log):
    raw = command(["cargo", "test", "--release", "--locked", "--bin", gui_binary(root), "--no-run",
                   "--message-format=json"], root, env, log)
    paths = []
    for line in raw.splitlines():
        if not line.startswith("{"):
            continue
        row = json.loads(line)
        if row.get("reason") == "compiler-artifact" and row.get("target", {}).get("name") == gui_binary(root) and row.get("profile", {}).get("test") and row.get("executable"):
            paths.append(Path(row["executable"]).resolve())
    require(len(paths) == 1 and paths[0].is_file(), "missing or ambiguous test binary")
    return paths[0]


def run(args):
    roots = {"base": args.base.resolve(), "candidate": args.candidate.resolve()}
    out = args.output.resolve()
    require(roots["base"] != roots["candidate"] and all(not out.is_relative_to(p) for p in roots.values()), "separate checkouts and external output required")
    require(not os.environ.get("CARGO_TARGET_DIR") and not os.environ.get("CARGO_BUILD_TARGET_DIR"), "unset shared target directory")
    require(not any(k in os.environ for k in ("NODES_PREVIEW_PHASES", "NODES_PREVIEW_DIGEST")), "unset instrumented benchmark flags")
    out.mkdir(parents=True, exist_ok=False)
    report = {"schema": 1, "status": "incomplete", "scope": "headless stock edit CPU preview proxy; not startup, memory or displayed FPS",
              "platform": platform.platform(), "machine": platform.machine(), "processor": platform.processor() or None,
              "logical_cpus": os.cpu_count(), "environment": {k: os.environ.get(k) for k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTUP_TOOLCHAIN", "CARGO_BUILD_TARGET", "RUNNER_OS", "RUNNER_ARCH", "ImageOS", "ImageVersion")},
              "outer_warmups_per_side": 1, "pairs": PAIRS, "thresholds": {"relative": .25, "absolute_ms": .5, "agreement": 5, "relative_mad": .15}, "order": [], "runs": []}
    try:
        ids = {side: identity(root, getattr(args, side + "_sha")) for side, root in roots.items()}
        report["checkouts"] = ids
        require(all(ids["base"][k] == ids["candidate"][k] for k in ("fixtures", "rustc", "cargo")), "fixture or toolchain mismatch")
        with tempfile.TemporaryDirectory(prefix="nodes-stock-target-") as tmp:
            envs = {side: dict(os.environ, CARGO_TARGET_DIR=str(Path(tmp) / side)) for side in roots}
            binaries = {side: build(root, envs[side], out / f"build-{side}.log") for side, root in roots.items()}
            hashes = {side: digest(exe) for side, exe in binaries.items()}
            report["binary_sha256"] = hashes
            sig = None
            for pair in range(PAIRS + 1):
                order = ["base", "candidate"] if pair % 2 == 0 else ["candidate", "base"]
                report["order"].append(order)
                for side in order:
                    raw = command([str(binaries[side]), "benchmark_stock_preview_latency", "--ignored", "--nocapture", "--test-threads=1"], roots[side], envs[side], out / f"{pair}-{side}.log", timeout=600)
                    receipt = parse(raw)
                    if sig is None:
                        sig = signature(receipt)
                    require(signature(receipt) == sig, "workload or output counts changed")
                    report["runs"].append({"pair": pair, "side": side, "warmup": pair == 0, **receipt})
            require(all(digest(exe) == hashes[side] for side, exe in binaries.items()), "binary changed during measurement")
            require(all(identity(root, ids[side]["sha"]) == ids[side] for side, root in roots.items()), "checkout or environment changed")
        report["metrics"] = {}
        for name in EDITS:
            for key in METRICS:
                samples = {side: [stats.median(r["rows"][name][key]) for r in report["runs"] if r["side"] == side and not r["warmup"]] for side in roots}
                report["metrics"][f"{name}.{key}"] = classify(samples["base"], samples["candidate"])
        statuses = {m["status"] for m in report["metrics"].values()}
        report["status"] = "regression" if "regression" in statuses else "inconclusive" if "inconclusive" in statuses else "no_regression_detected"
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError) as exc:
        report["error"] = str(exc)
        report["status"] = "invalid_or_unmeasured"
    (out / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8")
    print(report["status"])
    if report["status"] == "invalid_or_unmeasured":
        return 2
    return {"regression": 1, "inconclusive": 2}.get(report["status"], 0) if args.gate else 0


def self_test():
    h = dict(benchmark="stock_preview_latency", profile="release", examples=3, iterations_per_example=8, available_parallelism=2)
    rows = []
    for name, (node, parameter, edited) in EDITS.items():
        rows.append(dict(scenario="stock_morph_edit_to_completed_cpu_preview", path=name, edit_node=node, parameter=parameter, edited=edited, baseline=1., terminal=9, vertices=10, triangles=4, cycles=8, eval_ms=[2.] * 8, completed_frame_ms=[3.] * 8, paired_total_ms=[5.] * 8, eval_median_ms=2., completed_frame_median_ms=3., paired_total_proxy_median_ms=5., phases_ms=[], frame_digests=[], report_digests=[], **dict.fromkeys(CHECKS, True)))
    log = "test dummy ... " + json.dumps(h) + "\n" + "\n".join(map(json.dumps, rows)) + "\ntest result: ok. 1 passed; 0 failed;\n"
    require(len(parse(log)["rows"]) == 3, "valid synthetic receipt rejected")
    for invalid in (log.replace('"release"', '"debug"'), log + json.dumps(rows[0]), log.replace('"cycles": 8', '"cycles": 7'), log.replace('"eval_median_ms": 2.0', '"eval_median_ms": 0.0'), log.replace('"latest_evaluation_adopted": true', '"latest_evaluation_adopted": false'), log.replace('"paired_total_ms": [5.0', '"paired_total_ms": [NaN'), log.replace('1 passed', '0 passed')):
        try:
            parse(invalid)
        except ValueError:
            continue
        raise AssertionError("invalid synthetic receipt accepted")
    require(classify([10.] * 7, [13.] * 7)["status"] == "regression", "regression not detected")
    require(classify([10.] * 7, [10.] * 7)["status"] == "no_regression_detected", "equal samples")
    require(classify([10.] * 7, [13.] * 4 + [10.] * 3)["status"] == "inconclusive", "pair disagreement")
    require(classify([1., 2., 3., 4., 5., 6., 7.], [4.] * 7)["status"] == "inconclusive", "noise not detected")
    print("synthetic parser and paired classifier contract passed (no NODES measurements)")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--self-test", action="store_true")
    for side in ("base", "candidate"):
        p.add_argument("--" + side, type=Path)
        p.add_argument("--" + side + "-sha")
    p.add_argument("--output", type=Path)
    p.add_argument("--gate", action="store_true", help="fail on regression or inconclusive; dedicated machine only")
    args = p.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not all((args.base, args.candidate, args.base_sha, args.candidate_sha, args.output)):
        p.error("both checkouts, both full SHAs and a new output directory are required")
    return run(args)


if __name__ == "__main__":
    raise SystemExit(main())
