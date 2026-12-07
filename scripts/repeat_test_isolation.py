#!/usr/bin/env python3
"""Repeat existing Rust integration tests; preserve failures and exact provenance."""
import argparse
import json
import os
from pathlib import Path
import platform
import random
import re
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_TARGETS = (
    "stl_export_tests", "node_timing_tests", "diagnostics_cancellation",
    "cli_workflows", "export_3dm_tests", "robustness_tests",
)
DEFAULT_SEED = 20261208
CASE = re.compile(r"^test (.+) \.\.\. (ok|FAILED|ignored)(?:, .*)?$", re.M)
SUMMARY = re.compile(
    r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; "
    r"(\d+) ignored; \d+ measured; (\d+) filtered out;", re.M
)


def capture(args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def plan(targets, repeat, threads, seed):
    rng = random.Random(seed)
    for round_no in range(1, repeat + 1):
        jobs = [(target, count) for count in threads for target in targets]
        rng.shuffle(jobs)
        for target, count in jobs:
            yield round_no, target, count


def parse(output, returncode):
    summaries = SUMMARY.findall(output)
    cases = CASE.findall(output)
    result = {"returncode": returncode, "status": "incomplete", "cases": {}}
    if len(summaries) != 1 or len(dict(cases)) != len(cases):
        return result
    outcome, passed, failed, ignored, filtered = summaries[0]
    counts = dict(zip(("passed", "failed", "ignored", "filtered"),
                      map(int, (passed, failed, ignored, filtered))))
    result.update(counts, cases=dict(cases))
    actual = [sum(status == name for _, status in cases)
              for name in ("ok", "FAILED", "ignored")]
    if actual != [counts["passed"], counts["failed"], counts["ignored"]]:
        return result
    if counts["failed"]:
        result["status"] = "failed"
    elif (returncode == 0 and outcome == "ok" and counts["passed"] > 0
          and counts["filtered"] == 0):
        result["status"] = "passed"
    return result


def mixed_cases(records):
    outcomes = {}
    for record in records:
        if record["status"] not in ("passed", "failed"):
            continue
        for name, status in record["cases"].items():
            outcomes.setdefault((record["target"], name), set()).add(status)
    return [{"target": target, "test": name}
            for (target, name), states in sorted(outcomes.items())
            if {"ok", "FAILED"} <= states]


def inventory_changes(records):
    inventories = {}
    for record in records:
        if record["status"] in ("passed", "failed"):
            inventory = frozenset(record["cases"])
            inventories.setdefault(record["target"], set()).add(inventory)
    return sorted(target for target, variants in inventories.items() if len(variants) > 1)


def write_report(path, report):
    # Readers never mistake a partially written report for a completed campaign.
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n",
                         encoding="utf-8")
    temporary.replace(path)


def self_test():
    good = "test one ... ok\ntest two ... ignored, slow\n"
    good += "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0s\n"
    bad = "test one ... FAILED\n"
    bad += "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s\n"
    assert parse(good, 0)["status"] == "passed"
    assert parse(good, 1)["status"] == "incomplete"
    assert parse(bad, 101)["status"] == "failed"
    assert parse("compiler failed", 101)["status"] == "incomplete"
    assert parse(good.replace("test one ... ok\n", ""), 0)["status"] == "incomplete"
    assert parse(good.replace("0 filtered", "1 filtered"), 0)["status"] == "incomplete"
    assert parse("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;", 0)["status"] == "incomplete"
    jobs = list(plan(("a", "b"), 3, (1, 4), DEFAULT_SEED))
    assert jobs == list(plan(("a", "b"), 3, (1, 4), DEFAULT_SEED))
    assert len(jobs) == len(set(jobs)) == 12
    assert mixed_cases([dict(parse(good, 0), target="a"),
                        dict(parse(bad, 101), target="a")]) == [
                            {"target": "a", "test": "one"}]
    assert inventory_changes([dict(parse(good, 0), target="a"),
                              dict(parse(bad, 101), target="a")]) == ["a"]
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "report.json"
        write_report(path, {"complete": False})
        write_report(path, {"complete": True})
        assert json.loads(path.read_text(encoding="utf-8")) == {"complete": True}
    print("repeat audit self-test passed (synthetic log fixtures only)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--targets", nargs="+", default=None)
    parser.add_argument("--all-integration", action="store_true",
                        help="repeat every root-package tests/*.rs target")
    parser.add_argument("--repeat", type=int, default=2,
                        help="rounds per target and thread count")
    parser.add_argument("--threads", nargs="+", type=int, default=[1, 4])
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--expected-sha")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.output or not args.expected_sha:
        parser.error("--output and --expected-sha are required")
    if args.repeat < 2 or any(n < 1 for n in args.threads):
        parser.error("use at least two rounds and positive thread counts")
    if len(set(args.threads)) != len(args.threads):
        parser.error("thread counts must be unique")
    if args.targets and args.all_integration:
        parser.error("choose --targets or --all-integration")
    discovered = sorted(path.stem for path in (ROOT / "tests").glob("*.rs"))
    targets = args.targets or (discovered if args.all_integration else DEFAULT_TARGETS)
    if not targets or len(set(targets)) != len(targets) or set(targets) - set(discovered):
        parser.error("targets must be unique existing root integration targets")
    sha = capture(["git", "rev-parse", "HEAD"])
    if sha != args.expected_sha:
        parser.error("checkout SHA mismatch: " + sha)
    if capture(["git", "status", "--porcelain", "--untracked-files=no"]):
        parser.error("tracked checkout is dirty")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    report_path = output / "report.json"
    jobs = list(plan(targets, args.repeat, args.threads, args.seed))
    report = {
        "source_sha": sha, "seed": args.seed, "python": platform.python_version(),
        "platform": platform.platform(), "cargo": capture(["cargo", "--version"]),
        "rustc": capture(["rustc", "--version", "--verbose"]),
        "planned": [{"round": r, "target": t, "threads": n} for r, t, n in jobs],
        "records": [], "mixed_cases": [], "inventory_changes": [], "complete": False,
        "seed_scope": "target/thread schedule only; existing test RNG unchanged",
    }
    write_report(report_path, report)
    # A campaign gets its own temp root, shared across its rounds so leaked
    # files can affect later rounds and be observed. No process-global mutations.
    with tempfile.TemporaryDirectory(prefix="nodes-repeat-") as temporary:
        env = dict(os.environ, TMP=temporary, TEMP=temporary, TMPDIR=temporary,
                   CARGO_TERM_COLOR="never", RUST_BACKTRACE="1")
        for index, (round_no, target, threads) in enumerate(jobs, 1):
            command = ["cargo", "test", "--locked", "-p", "nodes", "--test", target,
                       "--", "--test-threads=" + str(threads), "--color", "never",
                       "--format", "pretty"]
            log = output / f"{index:04d}-{target}-t{threads}.log"
            record = {"round": round_no, "target": target, "threads": threads,
                      "command": command, "log": log.name, "status": "running"}
            report["records"].append(record)
            write_report(report_path, report)
            print(f"{index}/{len(jobs)} {target} threads={threads}", flush=True)
            start = time.monotonic()
            with log.open("wb") as stream:
                completed = subprocess.run(command, cwd=ROOT, env=env,
                                           stdout=stream, stderr=subprocess.STDOUT,
                                           check=False)
            record.update(parse(log.read_text(encoding="utf-8", errors="replace"),
                                completed.returncode))
            record["elapsed_seconds"] = round(time.monotonic() - start, 3)
            record["remaining_temp_entries"] = sorted(p.name for p in Path(temporary).iterdir())
            report["mixed_cases"] = mixed_cases(report["records"])
            report["inventory_changes"] = inventory_changes(report["records"])
            write_report(report_path, report)
            print(record["status"], flush=True)
    report["complete"] = True
    report["source_unchanged"] = (
        capture(["git", "rev-parse", "HEAD"]) == sha
        and not capture(["git", "status", "--porcelain", "--untracked-files=no"])
    )
    report["all_passed"] = (
        report["source_unchanged"] and len(report["records"]) == len(jobs)
        and not report["inventory_changes"]
        and all(record["status"] == "passed" for record in report["records"])
    )
    write_report(report_path, report)
    return 0 if report["all_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
