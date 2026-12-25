#!/usr/bin/env python3
"""Developer-only, same-source release profile experiment (no application dependency)."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
import zipfile

from compare_engine_perf import parse as parse_engine

ROOT = Path(__file__).resolve().parents[1]
TRAIN = ("examples/01.morph", "examples/curves/11-circle-divisions.morph")
HOLDOUT = ("examples/surface-exact-cylinder.morph", "examples/curves/15-line-intersection.morph")
PROFILES = {"fat": ("fat", "1"), "thin": ("thin", "1"), "thin8": ("thin", "8"), "pgo": ("thin", "1")}
EXE = ".exe" if os.name == "nt" else ""


def run(args, env=None, timeout=3600):
    start = time.perf_counter()
    p = subprocess.run([str(a) for a in args], cwd=ROOT, env=env,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       timeout=timeout, check=False)
    ms = (time.perf_counter() - start) * 1000
    if p.returncode:
        raise RuntimeError(f"{args}: exit {p.returncode}\n{p.stdout[-4000:]!r}\n{p.stderr[-8000:]!r}")
    return ms, p.stdout


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def summary(samples):
    if not samples or any(not math.isfinite(x) or x < 0 for x in samples):
        raise ValueError("missing or invalid measurements")
    ordered = sorted(samples)
    return {"samples": samples, "p50": statistics.median(samples),
            "p95": ordered[math.ceil(0.95 * len(ordered)) - 1]}


def stable_cli(raw):
    response = json.loads(raw)
    evaluation = response["result"]["evaluation"]
    if evaluation["cancelled"] or not evaluation["nodes"]:
        raise ValueError("incomplete evaluation")
    elapsed = evaluation.pop("elapsed_ms")
    for node in evaluation["nodes"]:
        node.pop("elapsed_ms")
        if "data" not in node:
            raise ValueError("missing node data")
    # Exact canonical JSON, including signed-zero differences; only timing is removed.
    return json.dumps(response, ensure_ascii=False, sort_keys=True, allow_nan=False), elapsed


def compare(actual, expected):
    if actual != expected:
        raise ValueError("reference/candidate CLI output differs (non-timing fields)")


def cargo_env(target, profile, flags=()):
    env = os.environ.copy()
    # Disallow hidden target-specific/flag overrides rather than measuring a different build.
    if any(k in env for k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
                              "CARGO_BUILD_RUSTFLAGS", "CARGO_BUILD_TARGET",
                              "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER")):
        raise ValueError("unset custom Rust build overrides before comparing")
    if any(k.startswith(("CARGO_TARGET_", "CARGO_PROFILE_RELEASE_")) and
           k != "CARGO_TARGET_DIR" for k in env):
        raise ValueError("unset custom target/release profile overrides")
    lto, units = PROFILES[profile]
    env.update(CARGO_TARGET_DIR=str(target), CARGO_INCREMENTAL="0",
               CARGO_PROFILE_RELEASE_LTO=lto, CARGO_PROFILE_RELEASE_CODEGEN_UNITS=units,
               CARGO_PROFILE_RELEASE_OPT_LEVEL="3", CARGO_PROFILE_RELEASE_STRIP="true",
               CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
    return env


def executable_from_messages(raw):
    candidates = []
    for line in raw.splitlines():
        msg = json.loads(line)
        if (msg.get("reason") == "compiler-artifact" and msg.get("executable")
                and msg.get("target", {}).get("name") == "engine_perf_tests"
                and msg.get("profile", {}).get("test")):
            candidates.append(Path(msg["executable"]))
    if len(candidates) != 1:
        raise ValueError("expected exactly one evaluator test executable")
    return candidates[0]


def build(work, profile, keep, flags=(), tests=True):
    target = work / "target"
    if target.exists():
        raise ValueError("expected a clean target directory")
    env = cargo_env(target, profile, flags)
    keep.mkdir()
    try:
        build_ms, _ = run(["cargo", "build", "--release", "--locked", "--bins"], env)
        names = ["NODES3D" + EXE, "nodes-cli" + EXE]
        for name in names:
            shutil.copy2(target / "release" / name, keep / name)
        result = {"build_ms": build_ms, "binaries": {
            name: {"bytes": (keep / name).stat().st_size, "sha256": sha(keep / name)}
            for name in names}}
        # Same compression for both binaries only; not the full shipped archive.
        archive = keep / "binaries.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            for name in names:
                z.write(keep / name, name)
        result["two_binary_zip_bytes"] = archive.stat().st_size
        if tests:
            test_ms, messages = run(["cargo", "test", "--release", "--locked",
                                     "--test", "engine_perf_tests", "--no-run",
                                     "--message-format=json"], env)
            shutil.copy2(executable_from_messages(messages), keep / ("engine-tests" + EXE))
            result["test_build_ms"] = test_ms
        return result
    finally:
        if target.exists():
            shutil.rmtree(target)


def evaluate(directory, fixture, env=None):
    return run([directory / ("nodes-cli" + EXE), "evaluate", ROOT / fixture], env, 120)


def train_pgo(work, report):
    raw = work / "raw"
    raw.mkdir()
    instrumented = work / "instrumented"
    report["instrumented"] = build(work, "pgo", instrumented,
                                   [f"-Cprofile-generate={raw}"], tests=False)
    env = os.environ.copy()
    env["LLVM_PROFILE_FILE"] = str(raw / "%m-%p.profraw")
    for fixture in TRAIN:
        for _ in range(3):
            _, result = evaluate(instrumented, fixture, env)
            stable_cli(result)
    profiles = sorted(raw.glob("*.profraw"))
    if not profiles or not all(p.stat().st_size for p in profiles):
        raise ValueError("missing PGO raw data")
    _, sysroot = run(["rustc", "--print", "sysroot"])
    _, info = run(["rustc", "-vV"])
    host = next(l.split(": ", 1)[1] for l in info.decode().splitlines() if l.startswith("host: "))
    profdata = Path(sysroot.decode().strip()) / "lib" / "rustlib" / host / "bin" / ("llvm-profdata" + EXE)
    merged = work / "merged.profdata"
    merge_ms, _ = run([profdata, "merge", "-o", merged, *profiles])
    report["training"] = {"fixtures": list(TRAIN), "repetitions": 3,
                          "raw_files": len(profiles), "merge_ms": merge_ms,
                          "profile_sha256": sha(merged)}
    return [f"-Cprofile-use={merged}"]


def validate_scalar_and_error(directory, work):
    # Generated scratch projects stay out of the committed editable-example registry.
    def node(i, kind, params, inputs):
        return {"id": i, "kind": kind, "name": kind, "position": [i * 100, 0],
                "params": params, "inputs": inputs, "preview": True}
    nodes = [node(0, "number", {"value": -0.0}, {}),
             node(1, "number", {"value": 3.0}, {}),
             node(2, "multiply", {}, {"a": 0, "b": 1}),
             node(3, "add", {"b": 7.0}, {"a": 2})]
    project = {"schema_version": 1, "name": "release oracle",
               "graph": {"nodes": nodes, "next_id": len(nodes)},
               "pan": [0, 0], "zoom": 1}
    fixture = work / "scalar.morph"
    fixture.write_text(json.dumps(project), encoding="utf-8")
    _, raw = evaluate(directory, fixture)
    stable, _ = stable_cli(raw)
    values = json.loads(raw)["result"]["evaluation"]["nodes"]
    for item, value in zip(values, [-0.0, 3.0, -0.0, 7.0], strict=True):
        data = item["data"]
        if data["branch_count"] != 1 or data["item_count"] != 1:
            raise ValueError("scalar tree shape changed")
        actual = data["preview"][0]["value"]
        if actual != value or math.copysign(1, actual) != math.copysign(1, value):
            raise ValueError("scalar analytic oracle mismatch")
    nodes.append(node(4, "divide", {"b": 0.0}, {"a": 1}))
    nodes.append(node(5, "add", {"b": 2.0}, {"a": 4}))
    project["graph"]["next_id"] = len(nodes)
    fixture.write_text(json.dumps(project), encoding="utf-8")
    p = subprocess.run([str(directory / ("nodes-cli" + EXE)), "evaluate", str(fixture)],
                       cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
    response = json.loads(p.stdout)
    if p.returncode != 1 or response["ok"] or response["error"]["code"] != "evaluation_failed":
        raise ValueError("expected divide-by-zero evaluation failure")
    errors = response["error"]["nodes"]
    if [error["node_id"] for error in errors] != [4, 5]:
        raise ValueError("incorrect error propagation")
    err = {k: response["error"][k] for k in ("code", "message", "nodes")}
    return {"scalar": hashlib.sha256(stable.encode()).hexdigest(),
            "error": json.dumps(err, sort_keys=True, ensure_ascii=False)}


def export_mesh(directory, work):
    # Exact bytes of one actual mesh output, stronger than CLI preview counts alone.
    destination = work / "oracle.stl"
    if destination.exists():
        destination.unlink()
    run([directory / ("nodes-cli" + EXE), "export-stl", ROOT / "examples/01.morph",
         destination], timeout=120)
    data = destination.read_bytes()
    if len(data) < 84:
        raise ValueError("invalid binary STL")
    triangles = int.from_bytes(data[80:84], "little")
    if not triangles or len(data) != 84 + 50 * triangles:
        raise ValueError("invalid STL triangle length")
    return {"triangles": triangles, "sha256": hashlib.sha256(data).hexdigest()}


def peak_kib(directory, fixture, work):
    # Separate Linux process; do not contaminate paired startup measurements.
    if platform.system() != "Linux" or not Path("/usr/bin/time").is_file():
        return None
    result = work / "rss.txt"
    run(["/usr/bin/time", "-f", "%M", "-o", result,
         directory / ("nodes-cli" + EXE), "evaluate", ROOT / fixture], timeout=120)
    return int(result.read_text().strip())


def experiment(work, modes, samples, report, save):
    paths = {name: work / name for name in modes}
    for name in modes:
        flags = train_pgo(work, report) if name == "pgo" else []
        report["builds"][name] = build(work, name, paths[name], flags)
        save()
    reference = None
    report["independent_oracles"] = {}
    for name in modes:
        oracle = validate_scalar_and_error(paths[name], work)
        oracle["stl"] = export_mesh(paths[name], work)
        report["independent_oracles"][name] = oracle
        save()
        if reference is None:
            reference = oracle
        else:
            compare(oracle, reference)
    expected = {}
    for fixture in TRAIN + HOLDOUT:
        _, raw = evaluate(paths["fat"], fixture)
        expected[fixture], _ = stable_cli(raw)
    values = {name: {} for name in modes}
    for sample in range(samples):
        # Rotate order to reduce drift; fresh processes, warm OS filesystem cache.
        order = modes[sample % len(modes):] + modes[:sample % len(modes)]
        for name in order:
            directory = paths[name]
            metrics = values[name]
            help_ms, _ = run([directory / ("nodes-cli" + EXE), "--help"], timeout=30)
            metrics.setdefault("cli_help_wall_ms", []).append(help_ms)
            for fixture in TRAIN + HOLDOUT:
                ms, raw = evaluate(directory, fixture)
                stable, elapsed = stable_cli(raw)
                compare(stable, expected[fixture])
                metrics.setdefault(fixture + ".wall_ms", []).append(ms)
                metrics.setdefault(fixture + ".engine_ms", []).append(elapsed)
            _, raw = run([directory / ("engine-tests" + EXE), "--nocapture", "--test-threads=1"],
                         timeout=120)
            for key, value in parse_engine(raw.decode()).items():
                metrics.setdefault("engine." + key, []).append(value)
        report["completed_samples"] = sample + 1
        report["raw_samples"] = values
        save()
    report["metrics"] = {name: {key: summary(series) for key, series in metrics.items()}
                         for name, metrics in values.items()}
    report["peak_rss_kib"] = {name: {fixture: peak_kib(paths[name], fixture, work)
                                    for fixture in HOLDOUT} for name in modes}
    report["cli_summary_sha256"] = {
        fixture: hashlib.sha256(value.encode()).hexdigest() for fixture, value in expected.items()}
    report["status"] = "measured_not_approved"


def self_test():
    assert summary([3, 1, 2])["p50"] == 2
    assert summary(list(range(1, 21)))["p95"] == 19
    sample = {"result": {"evaluation": {"elapsed_ms": 1.0, "cancelled": False,
               "nodes": [{"elapsed_ms": 0.5, "data": {"value": -0.0}}]}}}
    a, _ = stable_cli(json.dumps(sample))
    sample["result"]["evaluation"]["elapsed_ms"] = 2.0
    b, _ = stable_cli(json.dumps(sample))
    compare(a, b)
    sample["result"]["evaluation"]["nodes"][0]["data"]["value"] = 0.0
    c, _ = stable_cli(json.dumps(sample))
    for fn in (lambda: compare(a, c), lambda: summary([]), lambda: summary([float("nan")])):
        try:
            fn()
        except ValueError:
            pass
        else:
            raise AssertionError("invalid or changed evidence accepted")
    msg = {"reason": "compiler-artifact", "executable": "test", "target": {
        "name": "engine_perf_tests"}, "profile": {"test": True}}
    assert executable_from_messages(json.dumps(msg).encode()) == Path("test")
    print("release profile self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--profiles", nargs="+", choices=["thin", "thin8", "pgo"], default=["thin"])
    parser.add_argument("--samples", type=int, default=11)
    parser.add_argument("--expected-sha")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if not args.output or not args.expected_sha or not 7 <= args.samples <= 50:
        parser.error("require output, expected SHA and 7–50 samples")
    modes = ["fat"] + list(dict.fromkeys(args.profiles))
    if "pgo" in modes and "thin" not in modes:
        parser.error("PGO requires matching non-PGO thin control")
    _, revision = run(["git", "rev-parse", "HEAD"])
    if revision.decode().strip() != args.expected_sha:
        raise ValueError("checkout SHA mismatch")
    _, changes = run(["git", "status", "--porcelain", "--untracked-files=no"])
    if changes.strip():
        raise ValueError("tracked source is dirty")
    _, rust = run(["rustc", "-vV"])
    _, cargo = run(["cargo", "--version"])
    report = {"source_sha": args.expected_sha, "rustc": rust.decode(), "cargo": cargo.decode(),
              "platform": platform.platform(), "processor": platform.processor(),
              "logical_cpus": os.cpu_count(), "cargo_lock_sha256": sha(ROOT / "Cargo.lock"),
              "profile_settings": {name: PROFILES[name] for name in modes},
              "fixtures": {f: sha(ROOT / f) for f in TRAIN + HOLDOUT},
              "builds": {}, "status": "incomplete", "requested_samples": args.samples}
    def save():
        args.output.write_text(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
                               encoding="utf-8")
    save()
    try:
        run(["cargo", "fetch", "--locked"])
        with tempfile.TemporaryDirectory(prefix="nodes-prof-", dir=os.environ.get("RUNNER_TEMP")) as temp:
            experiment(Path(temp), modes, args.samples, report, save)
        _, changes = run(["git", "status", "--porcelain", "--untracked-files=no"])
        if changes.strip():
            raise ValueError("tracked source changed during experiment")
    except Exception as error:
        report["status"] = "failed"
        report["error"] = str(error)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
