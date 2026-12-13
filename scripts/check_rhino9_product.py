#!/usr/bin/env python3
"""Developer-only audit and dispatcher; no runtime dependency or parity claim."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import subprocess
import sys

CATEGORIES = set("direct_modeling freeform solids subd mesh point_cloud drafting rendering file_compatibility extensibility".split())
STATES = {"implemented", "partial", "unimplemented", "unverifiable"}
KINDS = {"source_reviewed", "document_reviewed", "path_indexed", "test_source_reviewed"}
ALLOWED_TESTS = {"wave_facade", "reality_precision_block", "nurbs_panel", "organic_sculpture", "twisted_vase"}
ROOT = Path(__file__).resolve().parents[1]
DATA = "docs/compatibility/rhino9-product"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_pairs(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def load(path):
    def reject_constant(value):
        raise ValueError(f"invalid JSON constant: {value}")
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_pairs,
                      parse_constant=reject_constant)


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def valid_path(value):
    return (nonempty(value) and not value.startswith("/") and "\\" not in value
            and ":" not in value and all(p not in {"", ".", ".."} for p in value.split("/"))
            and PurePosixPath(value).as_posix() == value)


def lint(matrix, catalog):
    require(matrix["schema_version"] == catalog["schema_version"] == 1, "unsupported schema")
    sha = matrix["baseline"]["main_sha"]
    require(isinstance(sha, str) and re.fullmatch(r"[0-9a-f]{40}", sha), "invalid baseline SHA")
    require(catalog["baseline_sha"] == sha, "scenario/matrix SHA mismatch")
    sources = matrix["official_sources"]
    require(bool(sources), "no official sources")
    for source in sources.values():
        require(source["url"].startswith("https://") and nonempty(source["scope"]), "invalid official source")
    require(matrix["baseline"]["rhino_actual_build_tested"] is None, "static snapshot cannot claim a Rhino run")
    require({i["number"] for i in matrix["issue_snapshot"]} >= {259, 261, 405, 407}, "required issue missing")
    ids, paths, categories = set(), set(), set()
    counts = Counter()
    for row in matrix["rows"]:
        rid = row["id"]
        require(nonempty(rid) and rid not in ids, f"duplicate/invalid row: {rid}")
        ids.add(rid)
        categories.add(row["category"])
        state = row["nodes_status"]
        require(state in STATES, f"{rid}: invalid status")
        counts[state] += 1
        require(row["verification"] == "not_run", f"{rid}: runtime evidence belongs in a separate result")
        require(row["priority"] in {"P0", "P1", "P2"}, f"{rid}: invalid priority")
        require(nonempty(row["gap"]) and nonempty(row["reproduction"]), f"{rid}: missing gap/reproduction")
        rhino = row["rhino"]
        require(nonempty(rhino["feature"]) and rhino["official_source"] in sources,
                f"{rid}: missing Rhino source")
        require(rhino["spec_detail"] in {"overview_only", "behavior_described", "details_unconfirmed"},
                f"{rid}: invalid spec detail")
        reviewed = False
        for evidence in row["evidence"]:
            require(valid_path(evidence["path"]) and evidence["kind"] in KINDS and nonempty(evidence["note"]),
                    f"{rid}: invalid evidence")
            paths.add(evidence["path"])
            reviewed |= evidence["kind"] != "path_indexed"
        require(state not in {"implemented", "unimplemented"} or reviewed,
                f"{rid}: strong status requires reviewed main evidence")
        require(all(type(p) is int and p > 0 for p in row["related_prs"]), f"{rid}: invalid PR number")
    require(categories == CATEGORIES, "missing or unexpected product category")
    scenario_ids, domains = set(), set()
    for scenario in catalog["scenarios"]:
        sid = scenario["id"]
        require(nonempty(sid) and sid not in scenario_ids, f"duplicate/invalid scenario: {sid}")
        scenario_ids.add(sid)
        domains.add(scenario["domain"])
        require(scenario["execution_status"] == scenario["manual_status"] == "not_run", f"{sid}: false run claim")
        require(bool(scenario["features"]) and set(scenario["features"]) <= ids, f"{sid}: unknown feature")
        for field in ("steps", "acceptance"):
            require(bool(scenario[field]) and all(nonempty(v) for v in scenario[field]), f"{sid}: missing {field}")
        require(nonempty(scenario["provenance"]), f"{sid}: missing provenance")
        fixture = scenario["fixture"]
        auto = scenario["automated"]
        if fixture is not None:
            require(valid_path(fixture) and fixture.endswith(".morph"), f"{sid}: invalid fixture")
            paths.add(fixture)
        if auto is not None:
            require(fixture is not None and auto["suite"] == "example_edit_workflows"
                    and auto["test"] in ALLOWED_TESTS and nonempty(auto["contract"]), f"{sid}: unknown test")
            paths.add("tests/example_edit_workflows.rs")
    require(domains >= {"architecture", "industrial_design", "sculpture", "digital_fabrication"}, "missing E2E domain")
    require({g["id"] for g in matrix["long_term_goals"]} == {"startup", "fps", "major_operations"}, "missing performance goal")
    require(all(g["status"] == "not_measured" for g in matrix["long_term_goals"]), "unmeasured goal claimed")
    return {"baseline_sha": sha, "rows": len(ids), "scenarios": len(scenario_ids),
            "status_counts": {s: counts[s] for s in sorted(STATES)}, "paths": sorted(paths)}


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_paths(root, summary):
    actual = set(git(root, "ls-tree", "-r", "--name-only", summary["baseline_sha"]).splitlines())
    missing = set(summary["paths"]) - actual
    require(not missing, f"baseline paths missing: {sorted(missing)}")


def observed_test_pass(code, log):
    # Cargo returns 0 for an unmatched --exact filter; require a single actual pass.
    return (code == 0 and re.search(r"(?m)^running 1 test\s*$", log) is not None
            and re.search(r"(?m)^test result: ok\. 1 passed; 0 failed; 0 ignored;", log) is not None)


def run(root, matrix_path, scenario_path, catalog, selected, out, timeout):
    scenario = next((s for s in catalog["scenarios"] if s["id"] == selected), None)
    require(scenario is not None, f"unknown scenario: {selected}")
    require(not out.is_relative_to(root), "output must be outside the repository")
    require(not out.exists(), "output directory must not exist")
    commit = git(root, "rev-parse", "HEAD")
    require(not git(root, "status", "--porcelain"), "clean checkout required")
    out.mkdir(parents=True)
    result = {"schema_version": 1, "scenario": selected, "source_commit": commit,
              "matrix_sha256": digest(matrix_path), "scenarios_sha256": digest(scenario_path),
              "platform": platform.platform(), "automated_status": "not_run", "manual_status": "not_run",
              "rhino_actual_build": None, "full_e2e_status": "not_run"}
    auto = scenario["automated"]
    if auto is None:
        result["reason"] = "Manual-only scenario; no automated substep"
    elif not shutil.which("cargo"):
        result["reason"] = "Cargo unavailable"
    else:
        fixture = root / scenario["fixture"]
        result["fixture_sha256"] = digest(fixture)
        command = ["cargo", "test", "--locked", "--test", auto["suite"], auto["test"], "--", "--exact"]
        result["command"] = command
        log_path = out / "cargo.log"
        with log_path.open("wb") as log:
            try:
                process = subprocess.run(command, cwd=root, stdout=log, stderr=subprocess.STDOUT,
                                         timeout=timeout, check=False)
                result["exit_code"] = process.returncode
            except subprocess.TimeoutExpired:
                result["reason"] = "Process timeout; no pass inferred"
            except OSError as exc:
                result["reason"] = str(exc)
        result["log_sha256"] = digest(log_path)
        with log_path.open("rb") as log:
            log.seek(max(0, log_path.stat().st_size - 65536))
            tail = log.read().decode("utf-8", errors="replace")
        result["automated_status"] = "passed" if observed_test_pass(result.get("exit_code"), tail) else "failed"
        if git(root, "rev-parse", "HEAD") != commit or git(root, "status", "--porcelain"):
            result["automated_status"] = "invalidated"
            result["reason"] = "Checkout changed during execution"
    (out / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))
    return 0 if result["automated_status"] == "passed" else 1


def self_test():
    valid = "running 1 test\ntest wave_facade ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 74 filtered out; finished in 0.1s\n"
    require(observed_test_pass(0, valid), "actual pass not recognized")
    require(not observed_test_pass(0, valid.replace("running 1 test", "running 0 tests")), "zero test accepted")
    require(not observed_test_pass(1, valid), "failed process accepted")
    require(not observed_test_pass(0, valid.replace("1 passed", "0 passed")), "zero pass accepted")
    require(not valid_path("../x") and not valid_path("/tmp/x") and not valid_path("C:/x"), "unsafe path accepted")
    require(valid_path("examples/01.morph"), "valid path rejected")
    try:
        unique_pairs([("a", 1), ("a", 2)])
    except ValueError:
        pass
    else:
        raise ValueError("duplicate JSON key accepted")
    print("7 developer contract checks passed; no NODES or Rhino runtime executed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    sub = parser.add_subparsers(dest="command", required=True)
    check = sub.add_parser("lint")
    check.add_argument("--verify-paths", action="store_true")
    execute = sub.add_parser("run")
    execute.add_argument("--scenario", required=True)
    execute.add_argument("--out-dir", type=Path, required=True)
    execute.add_argument("--timeout", type=int, default=900)
    sub.add_parser("self-test")
    args = parser.parse_args()
    if args.command == "self-test":
        self_test()
        return 0
    root = args.root.resolve()
    matrix_path, scenario_path = (root / DATA / name for name in ("matrix.json", "scenarios.json"))
    matrix, catalog = load(matrix_path), load(scenario_path)
    summary = lint(matrix, catalog)
    if args.command == "lint":
        if args.verify_paths:
            check_paths(root, summary)
        print(json.dumps(summary, indent=2))
        return 0
    require(1 <= args.timeout <= 3600, "timeout must be between 1 and 3600 seconds")
    check_paths(root, summary)
    return run(root, matrix_path, scenario_path, catalog, args.scenario, args.out_dir.resolve(), args.timeout)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, KeyError, TypeError, AttributeError, OSError, subprocess.SubprocessError) as exc:
        print(f"verification error: {exc}", file=sys.stderr)
        sys.exit(2)
