#!/usr/bin/env python3
"""Independent developer-only, Windows-first Cargo matrix with exact-SHA evidence.

Run from a clean checkout (Python 3.11+, rustup, MSVC C++ tools on Windows):
  python scripts/verify_cargo_feature_matrix.py --expected-sha FULL_SHA --output ../matrix-evidence
The output must be a new directory outside the checkout. Install toolchain 1.100.0
with Clippy first. No changes to manifests, lockfile, workflows or product code.
--self-test checks planning/classification without Rust. --allow-other-host is
explicitly non-Windows evidence. --skip-runtime omits the separate CLI probe.
This is not a physical GPU/GUI qualification or a release build.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
BASELINE = "1daf5712ac431d53aad5bdc8fa8db1e64cde10f5"
TOOLCHAIN = "1.100.0"
MEMBERS = {"nodes", "solidcraft-geom", "solidcraft-kernel", "solidcraft-sketch"}


def plan(metadata):
    """Fail closed on manifest drift; never invent package features."""
    members = set(metadata["workspace_members"])
    packages = {p["name"]: p for p in metadata["packages"] if p["id"] in members}
    expected = {name: set() for name in MEMBERS}
    expected["solidcraft-sketch"] = {"solver-profiling"}
    if set(packages) != MEMBERS or len(members) != len(MEMBERS):
        raise ValueError("workspace changed; re-audit matrix")
    for name, features in expected.items():
        if set(packages[name]["features"]) != features:
            raise ValueError("feature declarations changed: " + name)
    root = packages["nodes"]
    gpu = [d for d in root["dependencies"] if d["name"] == "wgpu"
           and d.get("kind") is None and d.get("target") is None]
    if (len(gpu) != 1 or gpu[0]["optional"] or gpu[0]["uses_default_features"]
            or set(gpu[0]["features"]) != {"std", "gles", "wgsl"}):
        raise ValueError("wgpu declaration changed; re-audit GPU profiles")
    bins = {t["name"] for t in root["targets"] if "bin" in t["kind"]}
    if bins != {"NODES3D", "nodes-cli"}:
        raise ValueError("binary targets changed; re-audit matrix")
    return {
        "standard": ["-p", "nodes", "--all-targets"],
        "workspace": ["--workspace", "--all-targets"],
        "cli-binary": ["-p", "nodes", "--bin", "nodes-cli"],
        "geometry-only": ["-p", "solidcraft-geom", "--all-targets"],
        "kernel-only": ["-p", "solidcraft-kernel", "--all-targets"],
        "sketch-default": ["-p", "solidcraft-sketch", "--all-targets"],
        "sketch-profiling": ["-p", "solidcraft-sketch", "--all-targets",
                             "--features", "solver-profiling"],
    }


def classify_cli(payload, mode):
    if payload.get("ok") is not True or payload.get("command") != "vector-add":
        return "failed"
    result = payload.get("result")
    if not isinstance(result, dict) or result.get("requested_mode") != mode:
        return "failed"
    if result.get("values") != [[5, 7, 9], [-3, 2, 0]]:
        return "failed"
    backend = result.get("backend")
    if mode == "cpu":
        return "passed" if backend == "cpu" and result.get("fallback") is None else "failed"
    if backend == "cpu_fallback" and result.get("fallback"):
        return "unverified_fallback"
    if backend == "wgpu_verified" and result.get("fallback") is None:
        adapter = result.get("adapter")
        if (isinstance(adapter, dict) and adapter.get("software") is False
                and adapter.get("device_type") in {"integrated_gpu", "discrete_gpu"}):
            return "passed"
        return "unverified_adapter"
    return "failed"


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args],
                                   text=True, encoding="utf-8").strip()


def guard(sha):
    if git("rev-parse", "HEAD") != sha:
        raise RuntimeError("checkout SHA mismatch")
    if git("status", "--porcelain", "--untracked-files=all"):
        raise RuntimeError("checkout is dirty; evidence invalid")


def run_step(name, argv, out, env, timeout):
    result = {"argv": argv, "status": "not_run", "exit_code": None,
              "stdout": name + ".out", "stderr": name + ".err"}
    start = time.monotonic()
    with (out / result["stdout"]).open("wb") as stdout, (out / result["stderr"]).open("wb") as stderr:
        try:
            proc = subprocess.run(argv, cwd=ROOT, env=env, stdout=stdout,
                                  stderr=stderr, timeout=timeout, check=False)
            result["exit_code"] = proc.returncode
            result["status"] = "passed" if proc.returncode == 0 else "failed"
        except subprocess.TimeoutExpired:
            result["status"] = "timeout"
        except OSError as exc:
            result["status"] = "error"
            result["error"] = str(exc)
    result["seconds"] = round(time.monotonic() - start, 3)
    return result


def execute(args):
    sha = args.expected_sha
    if not re.fullmatch("[0-9a-f]{40}", sha or ""):
        raise ValueError("--expected-sha must be a full lowercase commit SHA")
    out = Path(args.output).resolve()
    if out.is_relative_to(ROOT) or out.exists():
        raise ValueError("--output must be a new path outside the checkout")
    out.mkdir(parents=True, exist_ok=False)
    env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"),
               CARGO_TERM_COLOR="never", CARGO_INCREMENTAL="0")
    cargo = ["cargo", "+" + args.toolchain]
    report = {
        "schema": 1, "audit_baseline_sha": BASELINE, "expected_sha": sha,
        "observed_sha": None, "source_valid": False, "toolchain": args.toolchain,
        "host": None, "target": None, "overall": "incomplete", "setup": {},
        "profiles": {}, "runtime": {},
        "baseline_not_distinct_or_supported": {
            "root-no-default-features": "equivalent_to_standard (nodes has no features)",
            "minimal-desktop": "unsupported: no feature or package for minimal desktop",
            "gpu-enabled-build": "unsupported as distinct build: wgpu is mandatory",
            "gpu-disabled-build": "unsupported: wgpu is mandatory",
            "cli-without-gui-dependencies": "unsupported: same nodes package",
            "gpu-experiments": "excluded: separate experimental workspaces without committed locks",
        },
    }

    def save():
        temp = out / "report.tmp"
        temp.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        temp.replace(out / "report.json")

    def step(bucket, key, name, argv, timeout=None):
        guard(sha)
        result = run_step(name, argv, out, env, timeout or args.timeout)
        result["source_sha"] = sha
        bucket[key] = result
        save()
        guard(sha)
        if result["status"] == "timeout":
            # Cargo can leave child processes alive on Windows. Stop, do not reuse
            # this evidence/target directory; remaining stages stay not_run.
            raise RuntimeError("command timed out: " + name)
        return result

    def setup(name, argv):
        result = step(report["setup"], name, name, argv)
        if result["status"] != "passed":
            raise RuntimeError("setup failed: " + name)
        return (out / result["stdout"]).read_text(encoding="utf-8")

    try:
        report["observed_sha"] = git("rev-parse", "HEAD")
        guard(sha)
        rustc = setup("rustc", ["rustc", "+" + args.toolchain, "-vV"])
        host = next(line.split(": ", 1)[1] for line in rustc.splitlines()
                    if line.startswith("host: "))
        report["host"] = report["target"] = host
        if host != "x86_64-pc-windows-msvc" and not args.allow_other_host:
            raise RuntimeError("Windows x64 MSVC required; use --allow-other-host explicitly")
        setup("cargo", cargo + ["--version"])
        setup("clippy", cargo + ["clippy", "--version"])
        metadata = json.loads(setup("metadata", cargo + ["metadata", "--locked",
                                                         "--no-deps", "--format-version", "1"]))
        matrix = plan(metadata)
        report["declared_features"] = {p["name"]: p["features"] for p in metadata["packages"]
                                       if p["id"] in metadata["workspace_members"]}
        report["profiles"] = {name: {"source_sha": sha, "args": flags,
                                      **{k: {"status": "not_run"} for k in ("check", "clippy", "test")}}
                              for name, flags in matrix.items()}
        report["runtime"] = {mode: {"status": "not_run"} for mode in ("cpu", "gpu")}
        save()
        for name, flags in matrix.items():
            for cmd in ("check", "clippy", "test"):
                argv = cargo + [cmd, "--locked", "--target", host] + flags
                if cmd == "clippy":
                    argv += ["--", "-D", "warnings"]
                step(report["profiles"][name], cmd, name + "-" + cmd, argv)
        if not args.skip_runtime:
            fixture = out / "vectors.json"
            fixture.write_text('{"lhs":[[1,2,3],[-4,5,6]],"rhs":[[4,5,6],[1,-3,-6]]}', encoding="utf-8")
            for mode in ("cpu", "gpu"):
                result = step(report["runtime"], mode, "runtime-" + mode,
                              cargo + ["run", "--locked", "--target", host, "-p", "nodes",
                                       "--bin", "nodes-cli", "--", "vector-add", str(fixture), mode])
                if result["status"] == "passed":
                    try:
                        payload = json.loads((out / result["stdout"]).read_text(encoding="utf-8"))
                        result["status"] = classify_cli(payload, mode)
                        result["response"] = payload
                    except (ValueError, TypeError, AttributeError):
                        result["status"] = "failed"
                    save()
        guard(sha)
        report["source_valid"] = True
        builds_ok = all(row[k]["status"] == "passed" for row in report["profiles"].values()
                        for k in ("check", "clippy", "test"))
        runtime_ok = args.skip_runtime or (
            report["runtime"]["cpu"]["status"] == "passed"
            and report["runtime"]["gpu"]["status"] in
            {"passed", "unverified_fallback", "unverified_adapter"})
        report["overall"] = "passed_build_matrix" if builds_ok and runtime_ok else "failed"
        # GPU fallback/unknown adapter is not GPU success even if the build passes.
        if args.require_hardware_gpu and report["runtime"]["gpu"]["status"] != "passed":
            report["overall"] = "failed"
        return 0 if report["overall"] == "passed_build_matrix" else 1
    except (OSError, ValueError, KeyError, StopIteration, RuntimeError,
            subprocess.SubprocessError) as exc:
        report["error"] = str(exc)
        report["overall"] = "incomplete"
        return 1
    finally:
        save()
        print(out / "report.json")


class SelfTests(unittest.TestCase):
    def metadata(self):
        packages = [{"name": n, "id": n, "features": {"solver-profiling": []}
                     if n == "solidcraft-sketch" else {}, "dependencies": [], "targets": []}
                    for n in MEMBERS]
        root = next(p for p in packages if p["name"] == "nodes")
        root["dependencies"] = [{"name": "wgpu", "kind": None, "target": None,
                                 "optional": False, "uses_default_features": False,
                                 "features": ["std", "gles", "wgsl"]}]
        root["targets"] = [{"name": n, "kind": ["bin"]} for n in ("NODES3D", "nodes-cli")]
        return {"workspace_members": list(MEMBERS), "packages": packages}

    def test_plan(self):
        matrix = plan(self.metadata())
        self.assertEqual(len(matrix), 7)
        self.assertEqual(matrix["cli-binary"], ["-p", "nodes", "--bin", "nodes-cli"])
        self.assertEqual([n for n, flags in matrix.items() if "--features" in flags],
                         ["sketch-profiling"])

    def test_drift(self):
        for change in ("feature", "gpu", "bin"):
            with self.subTest(change=change):
                data = self.metadata()
                root = next(p for p in data["packages"] if p["name"] == "nodes")
                if change == "feature":
                    root["features"]["gpu"] = []
                elif change == "gpu":
                    root["dependencies"][0]["optional"] = True
                else:
                    root["targets"].append({"name": "new", "kind": ["bin"]})
                with self.assertRaises(ValueError):
                    plan(data)

    def test_runtime(self):
        result = {"requested_mode": "gpu", "values": [[5, 7, 9], [-3, 2, 0]],
                  "backend": "cpu_fallback", "fallback": "unavailable"}
        payload = {"ok": True, "command": "vector-add", "result": result}
        self.assertEqual(classify_cli(payload, "gpu"), "unverified_fallback")
        result.update(backend="wgpu_verified", fallback=None,
                      adapter={"software": True, "device_type": "cpu"})
        self.assertEqual(classify_cli(payload, "gpu"), "unverified_adapter")
        result["adapter"] = {"software": False, "device_type": "integrated_gpu"}
        self.assertEqual(classify_cli(payload, "gpu"), "passed")
        result["values"] = [[0]]
        self.assertEqual(classify_cli(payload, "gpu"), "failed")
        result.update(requested_mode="cpu", values=[[5, 7, 9], [-3, 2, 0]],
                      backend="cpu", fallback=None, adapter=None)
        self.assertEqual(classify_cli(payload, "cpu"), "passed")
        result["backend"] = "cpu_fallback"
        self.assertEqual(classify_cli(payload, "cpu"), "failed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--expected-sha")
    parser.add_argument("--output")
    parser.add_argument("--toolchain", default=TOOLCHAIN)
    parser.add_argument("--timeout", type=int, default=3600, help="seconds per command")
    parser.add_argument("--allow-other-host", action="store_true")
    parser.add_argument("--skip-runtime", action="store_true")
    parser.add_argument("--require-hardware-gpu", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner(verbosity=2).run(
            unittest.defaultTestLoader.loadTestsFromTestCase(SelfTests)).wasSuccessful() else 1
    if (not args.expected_sha or not args.output or args.timeout <= 0
            or (args.skip_runtime and args.require_hardware_gpu)):
        parser.error("expected SHA, new output path and positive timeout required; incompatible runtime flags")
    try:
        return execute(args)
    except ValueError as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    sys.exit(main())
