#!/usr/bin/env python3
"""Read-only, SHA-bound PR inventory. No dispatch, labels, merge or issue writes."""
import argparse
import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from datetime import datetime, timezone

SHA = re.compile(r"[0-9a-f]{40}\Z")
BLOCK = re.compile(r"(?m)^```nodes-coordination[ \t]*\r?\n([\s\S]*?)^```[ \t]*\r?$")
HOLD = {"do-not-merge", "no-auto-merge", "hold", "wip", "blocked"}
PRIORITY = {"P0": 0, "P1": 1, "P2": 2, "P3": 3}


def sha(value):
    return isinstance(value, str) and SHA.fullmatch(value) is not None


def numbers(value):
    return (isinstance(value, list) and all(type(n) is int and n > 0 for n in value)
            and len(set(value)) == len(value))


def declaration(body):
    blocks = BLOCK.findall(body or "")
    if len(blocks) != 1 or len(re.findall(r"(?m)^```nodes-coordination(?:[ \t]*$|[ \t]*\r$)", body or "")) != 1:
        return None
    try:
        d = json.loads(blocks[0])
        if (not isinstance(d, dict) or type(d.get("version")) is not int
                or d["version"] != 1 or d.get("priority") not in PRIORITY
                or d.get("state") not in ("active", "blocked", "review", "handoff")
                or not sha(d.get("base_sha")) or not numbers(d.get("depends_on"))
                or not numbers(d.get("issues")) or not isinstance(d.get("scope"), list)
                or not d["scope"] or not all(isinstance(s, str) and s and not s.startswith("/")
                    and ".." not in s.split("/") and not any(c in s for c in "*?[]\\")
                    for s in d["scope"])):
            return None
        return d
    except (ValueError, TypeError):
        return None


def covered(path, scope):
    return any(path == s or (s.endswith("/") and path.startswith(s)) for s in scope)


def file_paths(files):
    return sorted({p for f in files for p in (f["filename"], f.get("previous_filename")) if p})


def file_signature(files):
    # Only a candidate duplicate: identical paths/status/post-image IDs do not prove semantics.
    if not files or any(not sha(f.get("sha")) for f in files):
        return None
    rows = sorted((f["filename"], f.get("previous_filename") or "", f["status"], f["sha"])
                  for f in files)
    return hashlib.sha256(json.dumps(rows).encode()).hexdigest()


class Api:
    def __init__(self, repo, budget):
        self.repo, self.budget, self.calls = repo, budget, 0

    def get(self, path):
        if self.calls >= self.budget:
            raise RuntimeError("GET budget exhausted")
        self.calls += 1
        cmd = ["gh", "api", "--method", "GET", f"repos/{self.repo}/{path}"]
        try:
            result = subprocess.run(cmd, capture_output=True, text=True, timeout=45, check=True)
            return json.loads(result.stdout)
        except (subprocess.SubprocessError, ValueError, OSError) as exc:
            raise RuntimeError(f"GET failed: {path}: {type(exc).__name__}") from exc

    def pages(self, path, key=None):
        for page in range(1, 101):
            sep = "&" if "?" in path else "?"
            response = self.get(f"{path}{sep}per_page=100&page={page}")
            items = response[key] if key else response
            if not isinstance(items, list):
                raise RuntimeError("Expected paginated list")
            yield from items
            if len(items) < 100:
                return
        raise RuntimeError("Pagination limit exceeded")


def pr_identity(p):
    return (p["number"], p["head"]["sha"], p["base"]["ref"], p["base"]["sha"],
            p["draft"], p.get("updated_at"), p.get("body"),
            tuple(sorted(x["name"] for x in p["labels"])))


def main_sha(api):
    result = api.get("git/ref/heads/main")["object"]["sha"]
    if not sha(result):
        raise RuntimeError("Invalid main SHA")
    return result


def collect_checks(api, max_pages):
    """Bound the repository-wide CI observation window; never infer success from absence.

    The privileged candidate queue still queries exact-head runs independently.
    This read-only inventory prioritizes collecting every PR's actual file list.
    """
    index = {}
    seen = set()
    info = {"pages": 0, "unique_runs": 0, "total_count_first": None,
            "truncated_or_changed": True, "error": None}
    changed = False
    try:
        for page in range(1, max_pages + 1):
            response = api.get(f"actions/workflows/windows.yml/runs?event=pull_request&per_page=100&page={page}")
            runs, total = response["workflow_runs"], response["total_count"]
            if not isinstance(runs, list) or len(runs) > 100 or type(total) is not int or total < 0:
                raise RuntimeError("Invalid CI run page")
            info["pages"] = page
            if info["total_count_first"] is None:
                info["total_count_first"] = total
            elif total != info["total_count_first"]:
                changed = True
            for run in runs:
                run_id = run["id"]
                if run_id in seen:
                    changed = True
                seen.add(run_id)
                head = run.get("head_sha")
                if (not sha(head) or run.get("event") != "pull_request"
                        or (run.get("path") or "").split("@")[0] != ".github/workflows/windows.yml"):
                    continue
                for pr in run.get("pull_requests") or []:
                    if pr["head"]["sha"] != head:
                        continue
                    key = (pr["number"], head, pr["base"]["ref"])
                    old = index.get(key)
                    if old is None or (run_id, run["run_attempt"]) > (old["id"], old["run_attempt"]):
                        index[key] = run
            if len(runs) < 100 or len(seen) >= total:
                info["truncated_or_changed"] = changed or len(seen) != total
                break
    except (RuntimeError, KeyError, TypeError, ValueError) as exc:
        info["error"] = str(exc)
    info["unique_runs"] = len(seen)
    return index, info


def targeted_check(api, number, head, base_ref):
    """Read all exact-head Check pages or fail closed on changing/truncated results."""
    if not sha(head):
        raise RuntimeError("Invalid head for targeted Check")
    seen, matching, total = set(), [], None
    for page in range(1, 11):
        response = api.get(
            f"actions/workflows/windows.yml/runs?event=pull_request&head_sha={head}&per_page=100&page={page}")
        items, count = response["workflow_runs"], response["total_count"]
        if (not isinstance(items, list) or len(items) > 100
                or type(count) is not int or not 0 <= count <= 1000
                or (total is not None and count != total)):
            raise RuntimeError("Targeted Check result truncated or changed")
        total = count
        for run in items:
            if run["id"] in seen:
                raise RuntimeError("Duplicate targeted Check run")
            seen.add(run["id"])
            if (run.get("head_sha") == head and run.get("event") == "pull_request"
                    and (run.get("path") or "").split("@")[0] == ".github/workflows/windows.yml"
                    and any(p["number"] == number and p["head"]["sha"] == head
                            and p["base"]["ref"] == base_ref
                            for p in run.get("pull_requests") or [])):
                matching.append(run)
        if len(seen) == total:
            return max(matching, key=lambda r: (r["id"], r["run_attempt"]), default=None)
        if len(items) < 100 or len(seen) > total:
            raise RuntimeError("Incomplete targeted Check result")
    raise RuntimeError("Targeted Check pagination limit exceeded")


def ci_record(run):
    if run is None:
        return None
    return {k: run.get(k) for k in ("id", "run_attempt", "status", "conclusion", "head_sha")}


def add_missing_ci(api, rows, reserve):
    """After file coverage, spend remaining budget on unknown heads (never authorize)."""
    stats = {"attempted": 0, "observed": 0, "not_found": 0, "errors": 0,
             "not_attempted": 0}
    missing = sorted((r for r in rows if r.get("ci") is None),
                     key=lambda r: (r["draft"], r["number"]))
    for r in missing:
        if api.calls >= api.budget - reserve - 10:
            stats["not_attempted"] += 1
            r["targeted_ci"] = "budget_hold"
            continue
        stats["attempted"] += 1
        try:
            run = targeted_check(api, r["number"], r["head"], r["base"])
            if run is None:
                stats["not_found"] += 1
                r["targeted_ci"] = "no_matching_run"
                continue
            stats["observed"] += 1
            r["ci"] = ci_record(run)
            r["ci_source"] = "targeted_head_lookup"
            r["targeted_ci"] = "observed"
            # A later observation does not establish candidate proof or repair other holds.
            if "check_unknown" in r["holds"]:
                r["holds"].remove("check_unknown")
            if run["status"] != "completed":
                r["holds"].append("check_pending")
            elif run["conclusion"] != "success":
                r["holds"].append("check_failed_or_incomplete")
            else:
                r["holds"].append("targeted_success_needs_candidate_reinspection")
        except (RuntimeError, KeyError, TypeError, ValueError) as exc:
            stats["errors"] += 1
            r["targeted_ci"] = "lookup_error"
            r["targeted_ci_error"] = str(exc)
    return stats


def inspect(api, p, base, run_index):
    n, head = p["number"], p["head"]["sha"]
    if not sha(head):
        raise RuntimeError("Invalid PR head")
    detail = api.get(f"pulls/{n}")
    if pr_identity(detail) != pr_identity(p):
        raise RuntimeError("PR changed since enumeration")
    files = list(api.pages(f"pulls/{n}/files"))
    if len(files) != detail["changed_files"] or len(files) >= 3000:
        raise RuntimeError("Incomplete changed-file list")
    paths = file_paths(files)
    d = declaration(p.get("body"))
    reasons = []
    if p["draft"]:
        reasons.append("draft")
    if p["base"]["ref"] != "main":
        reasons.append("non_main_base")
    if p["base"]["sha"] != base:
        reasons.append("base_not_current")
    if not d:
        reasons.append("missing_or_invalid_declaration")
    else:
        if d["state"] != "review":
            reasons.append("declaration_not_review")
        if d.get("verified_sha") != head:
            reasons.append("declaration_head_not_verified")
        if any(not covered(path, d["scope"]) for path in paths):
            reasons.append("scope_mismatch")
        try:
            checked = datetime.fromisoformat(d["checked_at"].replace("Z", "+00:00"))
            age = (datetime.now(timezone.utc) - checked).total_seconds()
            if not 0 <= age <= 86400:
                reasons.append("stale_declaration")
        except (KeyError, TypeError, ValueError, AttributeError):
            reasons.append("invalid_declaration_timestamp")
    if HOLD.intersection(x["name"].lower() for x in p["labels"]):
        reasons.append("hold_label")
    if detail.get("mergeable") is not True or detail.get("mergeable_state") != "clean":
        reasons.append("conflict_or_mergeability_unknown")
    if detail.get("requested_reviewers") or detail.get("requested_teams"):
        reasons.append("review_requested")
    if any(path.startswith((".github/", "scripts/", ".cargo/")) or path.endswith("/build.rs")
           or path == "build.rs" for path in paths):
        reasons.append("manual_infrastructure_review")
    run = run_index.get((n, head, p["base"]["ref"]))
    ci_source = "workflow_window" if run is not None else None
    candidate = detail.get("merge_commit_sha")
    # A bounded inventory window is not sufficient for a candidate proof.
    # Requery the exact head before inspecting any apparently eligible success.
    if not reasons and run and run.get("status") == "completed" and run.get("conclusion") == "success":
        try:
            run = targeted_check(api, n, head, p["base"]["ref"])
            ci_source = "targeted_head_lookup" if run is not None else None
        except (RuntimeError, KeyError, TypeError, ValueError):
            # Preserve actual file evidence even if CI lookup fails.
            reasons.append("targeted_ci_lookup_failed")
            run, ci_source = None, None
    ci = ci_record(run)
    exact = False
    # Draft, stale, out-of-scope and other already-held entries do not consume
    # additional exact-candidate proof requests. Their CI observation is still recorded.
    proof_attempted = not reasons and bool(run and run["status"] == "completed"
                                          and run["conclusion"] == "success" and sha(candidate))
    if proof_attempted:
        commit = api.get(f"git/commits/{candidate}")
        if [x["sha"] for x in commit["parents"]] == [base, head]:
            jobs = list(api.pages(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs", "jobs"))
            good = {j["name"] for j in jobs if j["status"] == "completed" and j["conclusion"] == "success"}
            artifacts = list(api.pages(f"actions/runs/{run['id']}/artifacts", "artifacts"))
            names = {a["name"] for a in artifacts if not a["expired"]}
            exact = {"linux", "windows"} <= good and {
                f"NODES3D-linux-x64-{candidate}", f"NODES3D-windows-x64-{candidate}"} <= names
    if not exact:
        reasons.append("exact_candidate_check_missing" if proof_attempted or not reasons
                       else "exact_candidate_check_not_attempted_due_to_hold")
    if run is None:
        reasons.append("check_unknown")
    elif run["status"] != "completed":
        reasons.append("check_pending")
    elif run["conclusion"] != "success":
        reasons.append("check_failed_or_incomplete")
    if exact and not reasons:
        reviews = list(api.pages(f"pulls/{n}/reviews"))
        effective = {}
        for review in sorted(reviews, key=lambda r: r["id"]):
            if review["state"] in ("APPROVED", "CHANGES_REQUESTED", "DISMISSED"):
                effective[review["user"]["login"]] = review["state"]
        if "CHANGES_REQUESTED" in effective.values():
            reasons.append("changes_requested")
        combined = api.get(f"commits/{head}/status")
        if combined.get("total_count", 0) and combined["state"] != "success":
            reasons.append("commit_status_not_success")
        checks = list(api.pages(f"commits/{head}/check-runs?filter=latest", "check_runs"))
        if any(c["status"] != "completed" or c["conclusion"] not in ("success", "neutral", "skipped")
               for c in checks):
            reasons.append("other_checks_not_success")
    # This inventory deliberately does not authorize merge, even with successful checks.
    return {"number": n, "title": p["title"], "head": head, "base": p["base"]["ref"],
            "draft": p["draft"], "declaration": d, "paths": paths,
            "file_signature": file_signature(files), "ci": ci, "ci_source": ci_source, "candidate": candidate,
            "exact_regular_check": exact, "exact_proof_attempted": proof_attempted,
            "mergeable": detail.get("mergeable"),
            "mergeable_state": detail.get("mergeable_state"), "holds": reasons,
            "acceptance": "manual_review_required"}


def classify(rows, merged_dependencies):
    by_number = {r["number"]: r for r in rows}
    by_path, by_signature, by_issue = defaultdict(list), defaultdict(list), defaultdict(list)
    graph = {}
    for r in rows:
        n = r["number"]
        d = r.get("declaration") or {}
        deps = d.get("depends_on", [])
        graph[n] = set(dep for dep in deps if dep in by_number)
        for issue in d.get("issues", []):
            by_issue[issue].append(n)
        for dep in deps:
            if dep not in merged_dependencies:
                r["holds"].append(f"dependency_not_integrated:{dep}")
        for path in r.get("paths", []):
            by_path[path].append(n)
        if r.get("file_signature"):
            by_signature[r["file_signature"]].append(n)
    # Deterministic dependency-first ordering. A cycle or dependent on it remains blocked.
    remaining = set(graph)
    ordered = []
    while remaining:
        ready = [n for n in remaining if not (graph[n] & remaining)]
        if not ready:
            break
        n = min(ready, key=lambda i: (PRIORITY.get(
            (by_number[i].get("declaration") or {}).get("priority"), 4), i))
        ordered.append(n)
        remaining.remove(n)
    for n in sorted(remaining):
        by_number[n]["holds"].append("cycle_or_blocked_by_cycle")
    shared = {k: v for k, v in sorted(by_path.items()) if len(v) > 1}
    signatures = [v for v in by_signature.values() if len(v) > 1]
    for paths in shared.values():
        for n in paths:
            if "shared_path_review_required" not in by_number[n]["holds"]:
                by_number[n]["holds"].append("shared_path_review_required")
    for group in signatures:
        for n in group:
            by_number[n]["holds"].append("possible_duplicate_review_required")
    # No complete cross-PR overlap review is possible if even one open PR has
    # unknown actual scope. A partial batch is useful for diagnostics only.
    unknown_scope = sorted(r["number"] for r in rows if "detail_unknown" in r["holds"])
    for r in rows:
        if unknown_scope and "inventory_scope_incomplete" not in r["holds"]:
            r["holds"].append("inventory_scope_incomplete")
        r["classification"] = "hold" if r["holds"] else "review_candidate_only"
    return {"dependency_order": ordered, "cycle_or_blocked": sorted(remaining),
            "unknown_scope_prs": unknown_scope,
            "path_overlap": shared,
            "declared_issue_overlap": {k: v for k, v in sorted(by_issue.items()) if len(v) > 1},
            "possible_duplicate_file_signatures": signatures}


def audit(api, baseline, start, count, ci_pages):
    base = main_sha(api)
    initial = list(api.pages("pulls?state=open&sort=created&direction=asc"))
    issue_rows = list(api.pages("issues?state=open&sort=created&direction=asc"))
    issues = sorted(x["number"] for x in issue_rows if "pull_request" not in x)
    unique = {p["number"]: p for p in initial}
    selected = set(sorted(unique)[start:start + count])
    run_index, ci_window = collect_checks(api, ci_pages)
    rows = []
    # Leave room for the ending PR enumeration, even when the inventory grows.
    reserve = max(12, (len(initial) // 100) + 8)
    for n, p in sorted(unique.items()):
        try:
            if n not in selected:
                raise RuntimeError("Not selected in this detail batch")
            # Reserve GETs for ending snapshot and dependency resolution.
            if api.calls >= api.budget - reserve:
                raise RuntimeError("Budget reserve reached")
            rows.append(inspect(api, p, base, run_index))
        except (RuntimeError, KeyError, TypeError, ValueError) as exc:
            rows.append({"number": n, "title": p["title"], "head": p["head"]["sha"],
                         "base": p["base"]["ref"], "draft": p["draft"],
                         "declaration": declaration(p.get("body")), "paths": [],
                         "holds": ["detail_unknown"], "error": str(exc),
                         "ci": ci_record(run_index.get((n, p["head"]["sha"], p["base"]["ref"]))),
                         "ci_source": "workflow_window" if (n, p["head"]["sha"], p["base"]["ref"]) in run_index else None,
                         "acceptance": "not_verified"})
    integrated = set()
    dependencies = {dep for r in rows for dep in (r.get("declaration") or {}).get("depends_on", [])
                    if dep not in unique}
    for dep in sorted(dependencies):
        if api.calls >= api.budget - reserve:
            break
        try:
            p = api.get(f"pulls/{dep}")
            m = p.get("merge_commit_sha")
            if p.get("merged") and p["base"]["ref"] == "main" and sha(m):
                compare = api.get(f"compare/{m}...{base}")
                if compare["status"] in ("ahead", "identical") and compare["merge_base_commit"]["sha"] == m:
                    integrated.add(dep)
        except (RuntimeError, KeyError, TypeError, ValueError):
            pass
    targeted = add_missing_ci(api, rows, reserve)
    try:
        final = list(api.pages("pulls?state=open&sort=created&direction=asc"))
        end = main_sha(api)
        stable = (base == end and len(unique) == len(initial) == len(final)
                  and sorted(map(pr_identity, initial)) == sorted(map(pr_identity, final)))
    except (RuntimeError, KeyError, TypeError, ValueError):
        end, stable = None, False
    if not stable:
        for r in rows:
            r["holds"].append("snapshot_changed_or_unverified")
    if ci_window["error"]:
        for r in rows:
            r["holds"].append("ci_collection_error")
    result = classify(rows, integrated)
    return {"schema": 1, "read_only": True, "main_start": base, "main_end": end,
            "snapshot_stable": stable, "issue_baseline": baseline, "open_issues": issues,
            "issue_count_delta": len(issues) - baseline, "open_pr_count": len(unique),
            "api_calls": api.calls, "complete_details": all("detail_unknown" not in r["holds"] for r in rows),
            "ci_window": ci_window, "targeted_ci": targeted,
            "ci_observed_for_all_heads": not ci_window["error"] and all(r.get("ci") is not None for r in rows),
            "integrated_dependencies": sorted(integrated), **result, "prs": rows}


def self_test():
    def row(n, deps=(), paths=(), signature=None, holds=()):
        return {"number": n, "declaration": {"depends_on": list(deps), "priority": "P1"},
                "paths": list(paths), "file_signature": signature, "holds": list(holds)}
    a = row(1, (3,), ("a",), "same")
    b = row(2, (), ("a",), "same", ("exact_candidate_check_missing",))
    c = row(3, (8,))
    d = row(4, (5,))
    e = row(5, (4,))
    f = row(6, (4,))
    result = classify([a, b, c, d, e, f], {8})
    assert result["dependency_order"] == [2, 3, 1]
    assert result["cycle_or_blocked"] == [4, 5, 6]
    assert result["path_overlap"] == {"a": [1, 2]}
    assert result["possible_duplicate_file_signatures"] == [[1, 2]]
    assert "shared_path_review_required" in a["holds"]
    assert "possible_duplicate_review_required" in b["holds"]
    assert "dependency_not_integrated:3" in a["holds"]
    assert b["classification"] == "hold" and c["classification"] == "review_candidate_only"
    assert declaration("malformed") is None
    d = {"version": 1, "priority": "P0", "state": "review", "base_sha": "a" * 40,
         "issues": [1051], "depends_on": [], "scope": ["src/"]}
    block = "```nodes-coordination\n" + json.dumps(d) + "\n```"
    assert declaration(block) == d
    assert declaration(block + "\n" + block) is None
    assert declaration(block + "\n```nodes-coordination") is None
    assert declaration(block.replace('"issues": [1051]', '"issues": [true]')) is None
    class FailedApi:
        def get(self, path):
            raise RuntimeError("simulated unavailable API")
    try:
        main_sha(FailedApi())
    except RuntimeError:
        pass
    else:
        raise AssertionError("API failure was accepted")
    unknown = row(7, holds=("detail_unknown", "snapshot_changed_or_unverified"))
    otherwise_ready = row(8, paths=("src/independent.rs",))
    partial = classify([unknown, otherwise_ready], set())
    assert partial["unknown_scope_prs"] == [7]
    assert unknown["classification"] == "hold"
    assert otherwise_ready["classification"] == "hold"
    assert "inventory_scope_incomplete" in otherwise_ready["holds"]
    complete = row(8, paths=("src/independent.rs",))
    assert classify([complete], set())["unknown_scope_prs"] == []
    assert complete["classification"] == "review_candidate_only"
    assert covered("src/a.rs", ["src/"]) and not covered("src2/a.rs", ["src/"])
    assert file_paths([{"filename": "new", "previous_filename": "old"}]) == ["new", "old"]
    def run(run_id, head, pr_head, path=".github/workflows/windows.yml", base="main", attempt=1):
        return {"id": run_id, "run_attempt": attempt, "head_sha": head, "event": "pull_request",
                "path": path, "pull_requests": [{"number": 42, "head": {"sha": pr_head},
                                               "base": {"ref": base}}]}

    class RunApi:
        def __init__(self, items, total):
            self.items, self.total, self.calls = items, total, 0

        def get(self, path):
            self.calls += 1
            assert path == f"actions/workflows/windows.yml/runs?event=pull_request&per_page=100&page={self.calls}"
            return {"workflow_runs": self.items, "total_count": self.total}

    a_sha, b_sha = "a" * 40, "b" * 40
    sample = [run(3, a_sha, a_sha), run(2, a_sha, a_sha), run(4, b_sha, a_sha),
              run(5, a_sha, a_sha, path=".github/workflows/engine-perf.yml"),
              run(6, a_sha, a_sha, base="stack")]
    fake = RunApi(sample, len(sample))
    index, window = collect_checks(fake, 1)
    assert index[(42, a_sha, "main")]["id"] == 3
    assert index[(42, a_sha, "stack")]["id"] == 6
    assert (42, b_sha, "main") not in index
    assert not window["truncated_or_changed"] and fake.calls == 1
    limited = RunApi([run(i, a_sha, a_sha) for i in range(100)], 350)
    index, window = collect_checks(limited, 1)
    assert window["truncated_or_changed"] and limited.calls == 1
    index, window = collect_checks(FailedApi(), 1)
    assert not index and window["error"] and window["truncated_or_changed"]
    class TargetApi:
        def __init__(self, items, total):
            self.items, self.total, self.calls, self.budget = items, total, 0, 100
        def get(self, path):
            self.calls += 1
            assert f"head_sha={a_sha}" in path
            assert path.startswith("actions/workflows/windows.yml/runs?")
            return {"workflow_runs": self.items, "total_count": self.total}

    assert targeted_check(TargetApi(sample, len(sample)), 42, a_sha, "main")["id"] == 3
    assert targeted_check(TargetApi([], 0), 42, a_sha, "main") is None
    try:
        targeted_check(TargetApi([sample[0]], 2), 42, a_sha, "main")
    except RuntimeError:
        pass
    else:
        raise AssertionError("Incomplete targeted CI response was accepted")
    success = dict(sample[0], status="completed", conclusion="success")
    held = row(42, holds=("check_unknown", "exact_candidate_check_missing"))
    held.update(head=a_sha, base="main", draft=False, ci=None)
    assert add_missing_ci(TargetApi([success], 1), [held], 12)["observed"] == 1
    assert "targeted_success_needs_candidate_reinspection" in held["holds"]
    assert "exact_candidate_check_missing" in held["holds"]
    assert "check_unknown" not in held["holds"]
    print("merge audit self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default="07egta/NODES")
    parser.add_argument("--baseline", type=int, default=144)
    parser.add_argument("--budget", type=int, default=950)
    parser.add_argument("--ci-pages", type=int, choices=range(1, 11), default=10,
                        help="maximum 100-run pages for advisory CI observations")
    parser.add_argument("--start", type=int, default=0)
    parser.add_argument("--count", type=int, default=10000)
    parser.add_argument("--output", default="merge-audit.json")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", args.repo) or min(
            args.start, args.count, args.baseline, args.budget) < 0:
        parser.error("Invalid repository or bounds")
    report = audit(Api(args.repo, args.budget), args.baseline, args.start, args.count, args.ci_pages)
    with open(args.output, "w", encoding="utf-8") as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
        out.write("\n")
    print(f"Open issues: {len(report['open_issues'])}; PRs: {report['open_pr_count']}; "
          f"stable: {report['snapshot_stable']}; complete: {report['complete_details']}; "
          f"CI observed for every head: {report['ci_observed_for_all_heads']}")
    return 0 if (report["snapshot_stable"] and report["complete_details"]
                 and report["ci_observed_for_all_heads"]) else 2


if __name__ == "__main__":
    sys.exit(main())
