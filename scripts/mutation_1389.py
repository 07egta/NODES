#!/usr/bin/env python3
"""Bounded, seeded mutation campaign for NODES #1389 (development only).

No external Python packages or Cargo dependencies. Never mutate the caller's
checkout. Test artifacts and raw logs are retained outside the temporary tree.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import signal
import subprocess
import tempfile
import time

NEW = "mutation_1389_contract"
TREE = [("data_tree_tests", ""), ("data_tree_contracts", "")]
NUM = [("sum_rounding_regressions", ""), ("aggregate_numeric_regressions", "")]
BOOL = [("omega06_strict_boolean", ""), ("omega92_boolean", "")]
PORT = [("vector_xyz_ports", ""), ("dispatch_named_ports", ""),
        ("multi_output_evaluation_regressions", "")]
SAVE = [("persistence_tests", f) for f in
        ("manual_save", "invalid_save", "replacing_an_existing_save")]


def case(identifier, path, old, new, before, witness, equivalent=False):
    return dict(id=identifier, path=path, old=old, new=new, before=before,
                witness=witness, equivalent=equivalent)


CASES = [
    case("numeric-sticky", "src/number_aggregates.rs",
         "let sticky = lower_bits(words, shift - 1) || remainder != 0;",
         "let sticky = lower_bits(words, shift - 1);",
         NUM, "sticky_remainder_breaks_normal_ties"),
    case("path-depth", "src/data_tree.rs", "path.len() > MAX_DEPTH",
         "path.len() >= MAX_DEPTH", TREE, "exact_path_boundaries_are_inclusive"),
    case("path-index", "src/data_tree.rs", "n > i32::MAX as u32",
         "n >= i32::MAX as u32", TREE, "exact_path_boundaries_are_inclusive"),
    case("matching-budget", "src/data_tree.rs", "if count > remaining.min(MAX_ITEMS) {",
         "if count >= remaining.min(MAX_ITEMS) {", TREE,
         "exact_match_budget_includes_last_combination"),
    case("boolean-cancel", "crates/sc-kernel/src/boolean_checked.rs",
         'return result(Cancelled, None, diagnostics, "cancelled after native Boolean");',
         'return result(NumericalFailure, None, diagnostics, "cancelled after native Boolean");',
         BOOL, "boolean_midflight_cancel_is_not_numerical_failure"),
    case("port-axis", "src/multi_port.rs", "Y_PORT => 1.,", "Y_PORT => 0.,",
         PORT, "named_y_port_survives_save_and_parameter_edit"),
    case("save-name-limit", "src/persistence.rs", "self.name.len() > 1024",
         "self.name.len() >= 1024", SAVE, "utf8_name_limit_and_backup_preserve_exact_bytes"),
    case("save-backup-bytes", "src/persistence.rs",
         "atomic_write(&backup, |file| file.write_all(&previous))",
         'atomic_write(&backup, |file| file.write_all(b""))',
         SAVE, "utf8_name_limit_and_backup_preserve_exact_bytes"),
    # Pure usize comparison: a > b iff b < a, with no side effects.
    case("equivalent-depth-control", "src/data_tree.rs", "path.len() > MAX_DEPTH",
         "MAX_DEPTH < path.len()", TREE, "exact_path_boundaries_are_inclusive", True),
]


def replace_once(raw, old, new):
    old, new = old.encode("utf-8"), new.encode("utf-8")
    if raw.count(old) != 1 or old == new:
        raise ValueError("source anchor not unique or replacement identical")
    return raw.replace(old, new, 1)


RESULT = re.compile(r"test result: (ok|FAILED)\. (\d+) passed; (\d+) failed;")


def classify_test(code, output):
    match = RESULT.search(output)
    if match is None or int(match[2]) + int(match[3]) == 0:
        return "execution_error"  # crashes, zero tests, loader errors, etc.
    if code == 0 and match[1] == "ok" and int(match[3]) == 0:
        return "survived"
    if code == 101 and match[1] == "FAILED" and int(match[3]) > 0:
        return "killed"
    return "execution_error"


def combine(statuses):
    if "killed" in statuses:
        return "killed"
    if statuses and all(s == "survived" for s in statuses):
        return "survived"
    return "inconclusive"


def summarize(rows):
    paired = [r for r in rows if not r["equivalent"]
              and r.get("before_status") in ("killed", "survived")
              and r.get("after_status") in ("killed", "survived")]
    return dict(
        paired_non_equivalent=len(paired),
        before_killed=sum(r["before_status"] == "killed" for r in paired),
        after_killed=sum(r["after_status"] == "killed" for r in paired),
        newly_killed=[r["id"] for r in paired if r["before_status"] == "survived"
                      and r["after_status"] == "killed"],
        unresolved_survivors=[r["id"] for r in paired if r["after_status"] == "survived"],
        equivalent_controls=[dict(id=r["id"], outcome=r.get("outcome", "not_run"))
                             for r in rows if r["equivalent"]],
        inconclusive=[r["id"] for r in rows if r.get("outcome") in
                      (None, "not_run", "inconclusive")],
    )


def self_test():
    assert replace_once(b"x\r\na > b\r\n", "a > b", "b < a") == b"x\r\nb < a\r\n"
    for bad in (b"none", b"x x"):
        try:
            replace_once(bad, "x", "y")
        except ValueError:
            pass
        else:
            raise AssertionError("ambiguous anchor was accepted")
    assert classify_test(0, "test result: ok. 1 passed; 0 failed;") == "survived"
    assert classify_test(101, "test result: FAILED. 0 passed; 1 failed;") == "killed"
    assert classify_test(0, "test result: ok. 0 passed; 0 failed;") == "execution_error"
    assert classify_test(101, "error: could not compile") == "execution_error"
    assert classify_test(-11, "segfault") == "execution_error"
    assert combine(["killed", "timeout"]) == "killed"
    assert combine(["survived", "timeout"]) == "inconclusive"
    rows = [
        dict(id="a", equivalent=False, before_status="survived", after_status="killed",
             outcome="killed"),
        dict(id="b", equivalent=True, before_status="survived", after_status="survived",
             outcome="equivalent_control_survived"),
        dict(id="c", equivalent=False, outcome="not_run"),
    ]
    assert summarize(rows)["newly_killed"] == ["a"]
    assert summarize(rows)["paired_non_equivalent"] == 1
    assert summarize(rows)["inconclusive"] == ["c"]
    assert len({c["id"] for c in CASES}) == len(CASES)
    print("mutation harness self-test passed (not Rust mutation execution)")


class Campaign:
    def __init__(self, out, seconds):
        self.out = out
        self.deadline = time.monotonic() + seconds
        self.sequence = 0

    def run(self, label, args, cwd, env, limit):
        self.sequence += 1
        log = self.out / f"{self.sequence:03d}-{label}.log"
        limit = min(limit, self.deadline - time.monotonic())
        started = time.monotonic()
        if limit <= 0:
            return dict(kind="budget_exhausted"), ""
        kwargs = (dict(creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
                  if os.name == "nt" else dict(start_new_session=True))
        kind, code = "exit", None
        try:
            proc = subprocess.Popen(args, cwd=cwd, env=env, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT, **kwargs)
            try:
                raw, _ = proc.communicate(timeout=limit)
            except subprocess.TimeoutExpired:
                kind = "timeout"
                if os.name == "nt":
                    subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   check=False, timeout=20)
                else:
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                raw, _ = proc.communicate(timeout=20)
            code = proc.returncode
        except (OSError, subprocess.TimeoutExpired) as exc:
            kind, raw = "execution_error", str(exc).encode()
        log.write_bytes(raw)
        return dict(kind=kind, exit=code, log=log.name,
                    seconds=round(time.monotonic() - started, 3)), raw.decode("utf-8", "replace")

    def build(self, label, targets, cwd, env, limit):
        args = ["cargo", "test", "--locked", "--no-run", "--message-format=json"]
        for target in sorted(set(targets)):
            args.extend(["--test", target])
        record, output = self.run(label, args, cwd, env, limit)
        artifacts = {}
        if record["kind"] == "exit" and record["exit"] == 0:
            for line in output.splitlines():
                try:
                    obj = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if obj.get("reason") == "compiler-artifact" and obj.get("executable"):
                    target = obj.get("target", {})
                    if "test" in target.get("kind", []):
                        artifacts[target["name"]] = obj["executable"]
            if not set(targets) <= artifacts.keys():
                record["kind"] = "missing_test_artifact"
            else:
                record["kind"] = "built"
        elif record["kind"] == "exit":
            record["kind"] = "build_error"
        return record, artifacts

    def test(self, label, exe, filt, exact, cwd, env):
        args = [exe, "--test-threads=1"]
        if filt:
            args.append(filt)
        if exact:
            args.append("--exact")
        record, output = self.run(label, args, cwd, env, 180)
        record["status"] = (classify_test(record["exit"], output)
                            if record["kind"] == "exit" else record["kind"])
        return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--sha")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--seconds", type=int, default=3300)
    parser.add_argument("--case", action="append", choices=[c["id"] for c in CASES])
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.sha or not re.fullmatch("[0-9a-f]{40}", args.sha) or args.out is None:
        parser.error("provide full lowercase --sha and a new --out directory")
    if args.seconds <= 0:
        parser.error("--seconds must be positive")
    root = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"],
                                        text=True).strip()).resolve()
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root,
                                     text=True).strip()
    if actual != args.sha:
        parser.error("HEAD is not the requested SHA")
    out = args.out.resolve()
    if out == root or root in out.parents:
        parser.error("--out must be outside the caller checkout")
    out.mkdir(parents=True, exist_ok=False)
    selected = [c for c in CASES if not args.case or c["id"] in args.case]
    rows = [dict(c, outcome="not_run") for c in selected]
    report = dict(sha=actual, platform=platform.platform(), python=platform.python_version(),
                  cpu_count=os.cpu_count(), budget_seconds=args.seconds, cases=rows)
    campaign = Campaign(out, args.seconds)

    def checkpoint():
        report["summary"] = summarize(rows)
        temp = out / "report.tmp"
        temp.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n",
                        encoding="utf-8")
        temp.replace(out / "report.json")

    checkpoint()
    with tempfile.TemporaryDirectory(prefix="nodes-mutation-") as sandbox:
        work = Path(sandbox) / "source"
        env = os.environ.copy()
        env.update(CARGO_TARGET_DIR=str(Path(sandbox) / "target"),
                   CARGO_INCREMENTAL="0", CARGO_BUILD_JOBS="2",
                   CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0",
                   CARGO_TERM_COLOR="never", RUST_BACKTRACE="1")
        added = False
        try:
            subprocess.run(["git", "worktree", "add", "--detach", str(work), actual],
                           cwd=root, check=True, timeout=180)
            added = True
            report["compiler"], _ = campaign.run("rustc", ["rustc", "--version", "--verbose"],
                                                 work, env, 30)
            report["cargo"], _ = campaign.run("cargo", ["cargo", "--version"], work, env, 30)
            targets = {NEW, *(t for c in selected for t, _ in c["before"])}
            baseline, bins = campaign.build("baseline-build", targets, work, env, 1500)
            report["baseline_build"] = baseline
            checkpoint()
            if baseline["kind"] != "built":
                return 2
            old_results = {}
            for row in rows:
                cid = row["id"]
                old = []
                for target, filt in row["before"]:
                    key = (target, filt)
                    if key not in old_results:
                        old_results[key] = campaign.test("baseline-" + target, bins[target],
                                                         filt, False, work, env)
                    old.append(old_results[key])
                witness = campaign.test("baseline-" + cid, bins[NEW], row["witness"],
                                        True, work, env)
                row["baseline"] = dict(existing=old, added=witness)
                if any(x["status"] != "survived" for x in [*old, witness]):
                    row["reason"] = "baseline did not pass"
                checkpoint()

            # All baseline executables must run before the first source change.
            # Cargo can overwrite their paths when rebuilding a mutant.
            for row in rows:
                cid = row["id"]
                if "reason" in row:
                    continue
                source = work / row["path"]
                original = source.read_bytes()
                try:
                    mutated = replace_once(original, row["old"], row["new"])
                except ValueError as exc:
                    row["reason"] = str(exc)
                    checkpoint()
                    continue
                try:
                    source.write_bytes(mutated)
                    built, bins_mut = campaign.build(cid + "-build",
                        {NEW, *(t for t, _ in row["before"])}, work, env, 600)
                    row["build"] = built
                    if built["kind"] != "built":
                        row["outcome"] = "inconclusive"
                    else:
                        before = [campaign.test(cid + "-existing", bins_mut[t], f,
                                                False, work, env) for t, f in row["before"]]
                        after = campaign.test(cid + "-added", bins_mut[NEW], row["witness"],
                                              True, work, env)
                        row["existing_results"], row["added_result"] = before, after
                        statuses = [x["status"] for x in before]
                        # Do not hide a timeout or crash behind another killed test.
                        if any(s not in ("killed", "survived")
                               for s in [*statuses, after["status"]]):
                            row["outcome"] = "inconclusive"
                            checkpoint()
                            continue
                        row["before_status"] = combine(statuses)
                        row["after_status"] = combine([*statuses, after["status"]])
                        outcome = row["after_status"]
                        if row["equivalent"] and outcome != "inconclusive":
                            outcome = ("equivalent_control_survived" if outcome == "survived"
                                       else "equivalence_contradiction")
                        row["outcome"] = outcome
                finally:
                    source.write_bytes(original)
                checkpoint()
            summary = summarize(rows)
            print(json.dumps(summary, indent=2))
            if summary["inconclusive"]:
                return 2
            if any(r["outcome"] == "equivalence_contradiction" for r in rows):
                return 1
            if summary["paired_non_equivalent"] and not summary["after_killed"]:
                return 1  # positive-control failure, not a percentage gate
            return 0
        finally:
            checkpoint()
            if added:
                subprocess.run(["git", "worktree", "remove", "--force", str(work)],
                               cwd=root, check=True, timeout=180)


if __name__ == "__main__":
    raise SystemExit(main())
