#!/usr/bin/env python3
"""Developer-only Unix campaign driver; no dependencies outside the stdlib.
All fuzzing is in Rust. Python only prepares existing fixtures, enforces process
deadlines and writes reproducible evidence. Run from any working directory.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import signal
import struct
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    "morph", "morphpart", "ghx", "stl", "rhino", "step",
    "graph_request", "graph_edit", "data_tree", "geometry", "numeric", "multi_port",
)
FIXTURES = {
    "morph": ("examples/01.morph", "examples/03.morph"),
    "ghx": ("examples/interop/scalar-add.ghx", "examples/interop/scalar-point.ghx"),
    "stl": ("examples/05.stl",),
    "rhino": ("tests/fixtures/opennurbs/v7_my_mesh.3dm",
              "tests/fixtures/rhino/box_rhino8_a80.3dm"),
    "step": ("tests/fixtures/step/open-square.step",
             "tests/fixtures/step/uncertainty-open-cylinder.step"),
}
MAX_LEN = 65_536
LIMITS = ("-timeout=5", "-rss_limit_mb=2048", "-malloc_limit_mb=512")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def save_json(path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def generated(target):
    if target == "stl":
        yield "binary triangle", bytes(80) + struct.pack(
            "<I12fH", 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0)
        yield "impossible triangle count", bytes(80) + b"\xff" * 4
    elif target == "graph_edit":
        yield "transaction", bytes([0, 0, 0, 0, 0, 1, 2, 0, 0, 2, 0, 0])
        yield "invalid transaction", bytes([255] * 24)
    elif target == "data_tree":
        yield "valid paths", bytes([1, 0, 0, 0, 4, 2, 1, 1, 0, 7])
        yield "overdeep path", bytes([33, 0, 0, 0, 1])
        yield "invalid index", bytes([2, 255, 0, 0, 1])
    elif target == "geometry":
        yield "unit tetrahedron", struct.pack("<12d", 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1)
        yield "extreme/subnormal", struct.pack("<12d", *(
            [sys.float_info.max, -sys.float_info.max, 5e-324] * 4))
        yield "nonfinite", struct.pack("<12d", *([float("inf"), float("nan"), -0.] * 4))
    elif target == "numeric":
        for name, vars_, source in (
            ("divide", [1., -0., 0., 0.], b"x/y"),
            ("nonfinite", [float("nan"), float("inf"), -0., 5e-324], b"sqrt(x)+y"),
            ("overflow", [sys.float_info.max, 2., 1., 0.], b"x*y"),
            ("precedence", [1., 2., 3., 4.], b"sin(x)+y/(z-w)"),
        ):
            yield name, struct.pack("<4d", *vars_) + source
    elif target == "multi_port":
        yield "distinct axes", struct.pack("<3h", 2, 3, 5)
        yield "extreme axes", struct.pack("<3h", -32768, 32767, 0)
    else:
        yield "truncated", b"{"
    yield "zero byte", b"\0"


def seed_corpus(target, dest):
    dest.mkdir(parents=True)
    seeds = {}
    sources = [(name, (ROOT / name).read_bytes()) for name in FIXTURES.get(target, ())]
    sources += [(str(p.relative_to(ROOT)), p.read_bytes())
                for p in sorted((ROOT / "fuzz" / "seeds" / target).glob("*")) if p.is_file()]
    sources += list(generated(target))
    for origin, data in sources:
        if not 0 < len(data) <= MAX_LEN:
            raise ValueError(f"invalid seed length for {origin}: {len(data)}")
        sha = digest(data)
        seeds.setdefault(sha, {"bytes": len(data), "origins": []})["origins"].append(origin)
        (dest / sha).write_bytes(data)
    return seeds


def execute(command, log, timeout):
    start = time.monotonic()
    with log.open("wb") as stream:
        proc = subprocess.Popen(command, cwd=ROOT, stdout=stream,
                                stderr=subprocess.STDOUT, start_new_session=True)
        try:
            code = proc.wait(timeout=timeout)
            expired = False
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            code = proc.wait()
            expired = True
    return {"command": command, "exit_code": code, "outer_timeout": expired,
            "wall_seconds": round(time.monotonic() - start, 3)}


def inspect_log(path):
    result = {"coverage_edges": None, "features": None, "executions": None,
              "peak_rss_mb": None, "done": False, "diagnostics": []}
    patterns = {
        "coverage_edges": r"\bcov:\s*(\d+)",
        "features": r"\bft:\s*(\d+)",
        "executions": r"stat::number_of_executed_units:\s*(\d+)",
        "peak_rss_mb": r"stat::peak_rss_mb:\s*(\d+)",
    }
    with path.open(encoding="utf-8", errors="replace") as log:
        for line in log:
            for key, pattern in patterns.items():
                if match := re.search(pattern, line):
                    result[key] = int(match.group(1))
            if re.match(r"^#\d+\s+DONE\b", line):
                result["done"] = True
            for marker in ("ERROR: libFuzzer:", "ERROR: AddressSanitizer:",
                           "ERROR: LeakSanitizer:", "panicked at", "out-of-memory"):
                if marker in line and len(result["diagnostics"]) < 30:
                    result["diagnostics"].append(line.strip()[:500])
    return result


def artifact_inventory(directory):
    # Byte-identical inputs share a digest; distinct inputs may still be one bug.
    result = {}
    for path in sorted(directory.glob("*")):
        if path.is_file():
            sha = digest(path.read_bytes())
            result.setdefault(sha, []).append(path.name)
    return result


def classify(result):
    kinds = set()
    if result["outer_timeout"]:
        kinds.add("outer_timeout")
    for names in result["artifacts"].values():
        for name in names:
            kind = name.split("-", 1)[0]
            kinds.add(kind if kind in {"crash", "timeout", "oom", "leak"} else "artifact")
    for line in result["diagnostics"]:
        if "panicked at" in line:
            kinds.add("panic")
        if "AddressSanitizer" in line:
            kinds.add("asan")
        if "LeakSanitizer" in line:
            kinds.add("leak")
        if "timeout" in line.lower():
            kinds.add("timeout")
        if "out-of-memory" in line or "malloc" in line:
            kinds.add("oom")
        if "ERROR: libFuzzer:" in line:
            kinds.add("fuzzer_error")
    if result["exit_code"] != 0 and not kinds:
        kinds.add("unclassified_nonzero_exit")
    if not result["done"] or any(not result[k] for k in (
        "coverage_edges", "features", "executions", "peak_rss_mb"
    )):
        kinds.add("incomplete_statistics")
    return sorted(kinds)


def run_one(target, output, seconds, seed):
    folder = output / target
    folder.mkdir()
    corpus = folder / "corpus"
    artifacts = folder / "artifacts"
    artifacts.mkdir()
    seed_manifest = seed_corpus(target, corpus)
    save_json(folder / "seeds.json", seed_manifest)
    flags = [*LIMITS, f"-max_total_time={seconds}", f"-max_len={MAX_LEN}",
             f"-seed={seed}", "-print_final_stats=1", f"-artifact_prefix={artifacts}/"]
    command = ["cargo", "fuzz", "run", target, str(corpus), "--", *flags]
    log = folder / "fuzz.log"
    result = execute(command, log, seconds + 90)
    result.update(inspect_log(log))
    result["seed"] = seed
    result["seed_count"] = len(seed_manifest)
    result["budget_seconds"] = seconds
    result["artifacts"] = artifact_inventory(artifacts)
    result["failure_kinds"] = classify(result)
    result["status"] = "pass" if not result["failure_kinds"] else "failed_or_incomplete"
    # Only attempt bounded minimization when an actual crash artifact was saved.
    # Keep original bytes and log even if minimization fails or is nondeterministic.
    crash = next((p for p in sorted(artifacts.glob("crash-*")) if p.is_file()), None)
    if crash is not None:
        result["minimization"] = execute(
            ["cargo", "fuzz", "tmin", target, str(crash), "--", *LIMITS, "-runs=1000"],
            folder / "minimize.log", 60)
        result["minimization"]["original_sha256"] = digest(crash.read_bytes())
        # cargo-fuzz writes minimized inputs in its default artifact directory.
        result["minimization"]["default_artifacts"] = artifact_inventory(
            ROOT / "fuzz" / "artifacts" / target)
        result["minimization"]["note"] = "replay and verify the same failure before promotion"
    save_json(folder / "result.json", result)
    print(target, result["status"], "cov=", result["coverage_edges"],
          "exec=", result["executions"], flush=True)
    return result


class DriverTests(unittest.TestCase):
    def test_seed_and_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "seeds"
            seeds = seed_corpus("numeric", dest)
            self.assertGreaterEqual(len(seeds), 4)
            self.assertEqual(set(seeds), {digest(p.read_bytes()) for p in dest.iterdir()})

    def test_log_and_artifact_dedup(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            log = folder / "test.log"
            log.write_text("#10 DONE cov: 42 ft: 52\nstat::number_of_executed_units: 10\n")
            parsed = inspect_log(log)
            self.assertTrue(parsed["done"])
            self.assertEqual(parsed["coverage_edges"], 42)
            self.assertEqual(parsed["executions"], 10)
            (folder / "crash-a").write_bytes(b"same")
            (folder / "crash-b").write_bytes(b"same")
            self.assertEqual(len(artifact_inventory(folder)[digest(b"same")]), 2)

    @unittest.skipUnless(os.name == "posix", "process-group limit uses POSIX")
    def test_outer_timeout_and_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "log"
            result = execute([sys.executable, "-c", "import time; time.sleep(10)"], path, 0.1)
            self.assertTrue(result["outer_timeout"])
            result = execute([sys.executable, "-c", "raise SystemExit(7)"], path, 2)
            self.assertEqual(result["exit_code"], 7)
            self.assertFalse(result["outer_timeout"])

    def test_failure_classification(self):
        result = {"outer_timeout": False, "exit_code": 77, "done": False,
                  "coverage_edges": 1, "features": 2, "executions": 3, "peak_rss_mb": 4,
                  "artifacts": {"digest": ["crash-a", "oom-b"]},
                  "diagnostics": ["thread panicked at ...", "ERROR: AddressSanitizer:"]}
        self.assertEqual(classify(result), ["asan", "crash", "incomplete_statistics", "oom", "panic"])
        result.update(outer_timeout=True, exit_code=-9, artifacts={}, diagnostics=[])
        self.assertEqual(classify(result), ["incomplete_statistics", "outer_timeout"])
        result.update(outer_timeout=False, exit_code=0, done=True)
        self.assertEqual(classify(result), [])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=15)
    parser.add_argument("--seed", type=int, default=1385)
    parser.add_argument("--target", choices=TARGETS, action="append")
    parser.add_argument("--output", type=Path, default=ROOT / "fuzz" / "campaign")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner().run(
            unittest.defaultTestLoader.loadTestsFromTestCase(DriverTests)).wasSuccessful() else 1
    if os.name != "posix" or not 1 <= args.seconds <= 600 or not 1 <= args.seed <= 2**32 - 1:
        parser.error("Unix only; seconds 1..600; nonzero 32-bit seed")
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    selected = list(dict.fromkeys(args.target or TARGETS))
    info = {
        "sha": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "rustc": subprocess.check_output(["rustc", "-Vv"], text=True).strip(),
        "cargo_fuzz": subprocess.check_output(["cargo", "fuzz", "--version"], text=True).strip(),
        "platform": platform.platform(), "targets": selected,
        "limits": list(LIMITS), "max_input_bytes": MAX_LEN, "sanitizer": "address (cargo-fuzz default)",
        "seconds_per_target": args.seconds, "seed": args.seed,
    }
    save_json(out / "environment.json", info)
    results = {}
    for target in selected:
        results[target] = run_one(target, out, args.seconds, args.seed)
        save_json(out / "summary.json", results)
    return int(any(r["status"] != "pass" for r in results.values()))


if __name__ == "__main__":
    raise SystemExit(main())
