#!/usr/bin/env python3
"""Paired release regression corpus; only the checked-out candidate harness is used."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path, PurePosixPath
import platform
import statistics
import subprocess
import tempfile
import unittest

MANIFEST = "tests/fixtures/regression-corpus/manifest.json"
PROBE = "scripts/corpus_perf_probe.rs"
METRICS = {"load_ms", "cold_evaluate_ms", "warm_evaluate_ms", "edit_evaluate_ms",
           "geometry_audit_ms", "save_ms", "reload_ms", "reload_evaluate_ms"}
STL_METRICS = {"stl_export_ms", "stl_reimport_ms"}
REP_COUNT = 8


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def run(args, cwd=None, timeout=120):
    return subprocess.check_output(args, cwd=cwd, timeout=timeout, stderr=subprocess.PIPE)


def git(root, *args):
    return run(["git", "-C", str(root), *args])


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def git_blob(data):
    return hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()


def tracked(root, path):
    p = PurePosixPath(path)
    require(not p.is_absolute() and ".." not in p.parts and "\\" not in path,
            "invalid repository-relative path")
    return git(root, "show", "HEAD:" + path)


def finite(x):
    return type(x) in (int, float) and math.isfinite(x)


def inventory(root):
    manifest = json.loads(tracked(root, MANIFEST))
    require(manifest["schema"] == 1, "manifest schema")
    cases = manifest["cases"]
    require(len(cases) == 100 and len({x["id"] for x in cases}) == 100 and
            len({x["path"] for x in cases}) == 100, "expected 100 distinct cases")
    require(sum(x["representative"] for x in cases) == REP_COUNT, "representative coverage")
    seen = set()
    data = []
    for c in cases:
        blob = tracked(root, c["path"])
        if c["source"] == "existing_repository_example":
            require(c["path"].startswith("examples/") and git_blob(blob) == c["blob_sha"],
                    "unreviewed example change: " + c["id"])
            require(c["source_revision"] == manifest["source_revision"], "source revision")
            seen.add(c["path"])
        else:
            require(c["source"] == "original_analytic_design" and c["representative"] and
                    c["path"].startswith("tests/fixtures/regression-corpus/") and
                    all(finite(c[k]) for k in ("expected_before", "expected_after")),
                    "missing original provenance/oracle")
        require(bool(c["license_note"]) and bool(c["category"]) and finite(c["value"]),
                "incomplete provenance/edit")
        project = json.loads(blob)
        require(project["schema_version"] == 1, "unexpected project schema")
        nodes = {x["id"]: x for x in project["graph"]["nodes"]}
        node = nodes[c["edit_node"]]
        require(c["terminal"] in nodes and c["parameter"] in node["params"] and
                c["parameter"] not in node["inputs"] and not node.get("off", False) and
                node["params"][c["parameter"]] != c["value"], "ineffective edit: " + c["id"])
        if c["representative"]:
            require(c["oracle_node"] in nodes, "oracle node missing")
        data.append((c, blob))
    require(len(seen) == 92, "existing example count")
    return data


def quantiles(values):
    require(values and all(finite(v) and v > 0 for v in values), "invalid sample")
    ordered = sorted(values)
    return {"p50": statistics.median(values), "p95": ordered[math.ceil(.95*len(values))-1],
            "p99": ordered[math.ceil(.99*len(values))-1], "min": ordered[0],
            "max": ordered[-1], "stdev": statistics.stdev(values) if len(values)>1 else None,
            "n": len(values)}


def compare_metric(base, candidate, floor, relative=.20):
    require(len(base) == len(candidate), "unpaired samples")
    b, c = quantiles(base), quantiles(candidate)
    result = {"base": b, "candidate": c, "p50_speedup": b["p50"]/c["p50"],
              "absolute_floor": floor, "relative_threshold": relative}
    if len(base) < 7:
        return dict(result, status="INSUFFICIENT_REPEATS", goal_10x="UNMEASURED")
    def worse(x, y):
        return y-x > max(floor, relative*x)
    paired = sum(worse(x,y) for x,y in zip(base,candidate))
    median_worse = worse(b["p50"], c["p50"])
    tail_worse = worse(b["p95"], c["p95"])
    consistent = paired >= math.ceil(.70*len(base))
    status = ("REGRESSION" if consistent and (median_worse or tail_worse) else
              "INCONCLUSIVE" if median_worse or tail_worse or consistent else "PASS")
    return dict(result, status=status, worse_pairs=paired,
                goal_10x="MET" if result["p50_speedup"]>=10 and
                sum(x/y>=10 for x,y in zip(base,candidate))>=math.ceil(.70*len(base))
                else "NOT_MET")


def same(a, b):
    # Counts, IDs, branch paths, fingerprints and types are exact; finite floats
    # allow independent numerical tolerance. Ordered geometry hash changes require review.
    if isinstance(a, bool) or isinstance(b, bool):
        return type(a)==type(b) and a==b
    if finite(a) and finite(b):
        if type(a) is int and type(b) is int:
            return a == b
        return math.isclose(a, b, rel_tol=1e-8, abs_tol=1e-8)
    if type(a) != type(b):
        return False
    if isinstance(a, dict):
        return a.keys()==b.keys() and all(same(a[k],b[k]) for k in a)
    if isinstance(a, list):
        return len(a)==len(b) and all(same(x,y) for x,y in zip(a,b))
    return a == b


def validate_result(row, case):
    require(row["schema"] == 1 and row["id"] == case["id"] and row["status"] == "PASS"
            and row["debug_assertions"] is False, "probe identity/profile/status")
    require(set(row["times_ms"]) == METRICS | (STL_METRICS if case["stl"] else set()),
            "missing phase timing")
    require(all(finite(v) and v>0 for v in row["times_ms"].values()), "invalid phase timing")
    for phase in ("before", "edited"):
        require(row[phase]["kind"] == case["kind"] and row[phase]["items"] > 0,
                "invalid terminal")
        if case["representative"]:
            expected = case["expected_before" if phase=="before" else "expected_after"]
            oracle = row[phase+"_oracle"]
            require(finite(oracle["actual"]) and abs(oracle["actual"]-expected)
                    <= max(1e-8,abs(expected)*1e-8), "independent analytic oracle")
    if case["stl"]:
        require(row["stl"]["export"]["triangles"] == row["stl"]["reimport"]["triangles"],
                "STL count changed")


def build(root, source, out, role, expected_sha):
    sha = git(root, "rev-parse", "HEAD").decode().strip()
    require(sha == expected_sha, "checkout SHA mismatch: " + role)
    require(not git(root, "status", "--porcelain", "--untracked-files=no").strip(),
            "dirty tracked files: " + role)
    dest = root/"examples"/"corpus_perf_probe.rs"
    require(not dest.exists(), "refusing to overwrite " + str(dest))
    target = root/"target"/"corpus-perf"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_INCREMENTAL="0")
    try:
        dest.write_bytes(source)
        with (out/("build-"+role+".log")).open("wb") as log:
            subprocess.run(["cargo","build","--release","--locked","--example","corpus_perf_probe"],
                           cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT,
                           check=True, timeout=5400)
    finally:
        dest.unlink(missing_ok=True)
    exe = target/"release"/"examples"/("corpus_perf_probe.exe" if os.name=="nt" else "corpus_perf_probe")
    return exe, {"sha":sha,"executable_sha256":sha256(exe.read_bytes()),
                 "cargo_lock_sha256":sha256(tracked(root,"Cargo.lock")),
                 "cargo_toml_sha256":sha256(tracked(root,"Cargo.toml")),
                 "rustc":run(["rustc","-vV"],root).decode().strip(),
                 "cargo":run(["cargo","-V"],root).decode().strip()}


def measure(exe, root, path, case_path, case, timeout):
    try:
        with tempfile.TemporaryDirectory(prefix="nodes-corpus-output-") as directory:
            p = subprocess.run([str(exe),str(path),str(case_path),directory],cwd=root,
                               capture_output=True,timeout=timeout)
        if p.returncode:
            return {"status":"FAILED","exit_code":p.returncode,
                    "stderr":p.stderr.decode(errors="replace")[-16000:]}
        row=json.loads(p.stdout)
        validate_result(row,case)
        return row
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, TypeError) as e:
        return {"status":"FAILED","error":str(e)}


def evaluate_pairs(case, sides):
    all_rows = sides[0]+sides[1]
    if any(row["status"]!="PASS" for row in all_rows):
        return {"status":"FAILED","metrics":{}}
    keys=("before","edited","before_oracle","edited_oracle","stl")
    # Compare each run, not just one median: nondeterminism and shape change are review failures.
    first=all_rows[0]
    if not all(same(first[k],row[k]) for k in keys for row in all_rows):
        return {"status":"GEOMETRY_OR_NONDETERMINISM_REVIEW","metrics":{}}
    metrics={}
    for key in sorted(first["times_ms"]):
        metrics[key]=compare_metric(*[[r["times_ms"][key] for r in side] for side in sides],1.)
    methods={r.get("memory_method") for r in all_rows}
    if len(methods)==1 and None not in methods and all(
            finite(r.get("peak_rss_bytes")) and r["peak_rss_bytes"]>0 for r in all_rows):
        metrics["peak_rss_bytes"]=compare_metric(*[[r["peak_rss_bytes"] for r in side]
                                                 for side in sides],16*1024*1024)
        metrics["peak_rss_bytes"]["method"]=methods.pop()
        metrics["peak_rss_bytes"].pop("goal_10x")
    else:
        metrics["peak_rss_bytes"]={"status":"UNMEASURED"}
    statuses={v["status"] for v in metrics.values()}
    status=("REGRESSION" if "REGRESSION" in statuses else
            "INCONCLUSIVE" if "INCONCLUSIVE" in statuses or "UNMEASURED" in statuses else
            "PASS_MEASURED_SUBSET" if "INSUFFICIENT_REPEATS" not in statuses else "SMOKE_ONLY")
    return {"status":status,"metrics":metrics}


def desktop_evidence(path, revisions):
    """Opt-in operator-supplied physical evidence, never fabricated by hosted CI.
    Each paired sample is a run-level statistic; retain the original raw trace separately.
    """
    raw=json.loads(path.read_bytes())
    require(raw["schema"]==1 and raw["environment_kind"]=="physical_windows" and
            raw["revisions"]==[r["sha"] for r in revisions] and
            raw["machine"] and raw["conditions"] and raw["capture_protocol"],
            "desktop evidence identity/conditions")
    metrics={}
    for key, unit_floor, target in (
        ("cold_input_ready_ms",50.,1000.),("warm_input_ready_ms",50.,1000.),
        ("presented_interval_p95_ms",.5,1000/60),("idle_cpu_percent",.2,1.),
        ("energy_j",.5,None)):
        if key not in raw["metrics"]:
            metrics[key]={"status":"UNMEASURED"}
            continue
        metric=raw["metrics"][key]
        require(metric["method"] and metric["raw_trace_sha256"] and
                len(metric["base"])>=7 and len(metric["base"])==len(metric["candidate"]),
                "missing desktop trace/paired repetitions")
        if key=="presented_interval_p95_ms":
            require(metric["method"]=="presentmon_pid_swapchain_displayed_intervals",
                    "CPU callback timing is not presented frame timing")
        if key.endswith("input_ready_ms"):
            require(metric["method"]=="verified_normal_input_ready",
                    "startup probe is not normal input readiness")
        result=compare_metric(metric["base"],metric["candidate"],unit_floor)
        result.pop("goal_10x")
        if target is not None:
            result["target"]=target
            result["target_status"]="MET_IN_CAPTURED_RUNS" if max(metric["candidate"])<=target else "NOT_MET_IN_CAPTURED_RUNS"
        metrics[key]=result
    return {"status":"OPERATOR_SUPPLIED_PHYSICAL_EVIDENCE","sha256":sha256(path.read_bytes()),
            "raw":raw,"metrics":metrics}


def write_report(path, report):
    temporary=path.with_suffix(".tmp")
    temporary.write_text(json.dumps(report,indent=2,ensure_ascii=False,allow_nan=False)+"\n",encoding="utf-8")
    temporary.replace(path)


def compare(args):
    roots=[args.base.resolve(),args.candidate.resolve()]
    require(roots[0]!=roots[1],"separate checkouts required")
    out=args.output.resolve()
    out.mkdir(parents=True,exist_ok=False)
    path=out/"report.json"
    report={"schema":1,"status":"INCOMPLETE","environment":{"kind":args.environment,
            "platform":platform.platform(),"processor":platform.processor(),
            "logical_cpu_count":os.cpu_count(),"conditions":args.conditions,
            "rustflags":os.getenv("RUSTFLAGS"),"cargo_encoded_rustflags":os.getenv("CARGO_ENCODED_RUSTFLAGS")},
            "paired_order":"AB/BA alternating; one excluded warmup per side for repeated cases",
            "tail_note":"nearest-rank p95/p99 are maxima with seven repeats; not stable tail estimates",
            "goals":{"normal_input_ready_1s":"UNMEASURED","presented_60fps":"UNMEASURED",
                     "major_operations_10x":"SEE_PER_METRIC_RELATIVE_TO_SELECTED_BASE",
                     "idle_cpu":"UNMEASURED","energy":"UNMEASURED"},"cases":[]}
    write_report(path,report)
    try:
        require(7<=args.pairs<=31 and args.pairs%2==1,"use an odd 7..31 paired repeats")
        cases=inventory(roots[1])
        source=tracked(roots[1],PROBE)
        report["probe_sha256"]=sha256(source)
        report["manifest_sha256"]=sha256(tracked(roots[1],MANIFEST))
        built=[build(root,source,out,role,sha) for root,role,sha in
               zip(roots,("base","candidate"),(args.base_sha,args.candidate_sha))]
        revisions=[x[1] for x in built]
        require(revisions[0]["rustc"]==revisions[1]["rustc"] and revisions[0]["cargo"]==revisions[1]["cargo"],
                "compiler mismatch")
        report["revisions"]=revisions
        if args.desktop_evidence:
            report["desktop"]=desktop_evidence(args.desktop_evidence,revisions)
            metrics=report["desktop"]["metrics"]
            for key,goal in (("cold_input_ready_ms","normal_input_ready_1s"),
                             ("presented_interval_p95_ms","presented_60fps"),
                             ("idle_cpu_percent","idle_cpu")):
                report["goals"][goal]=metrics[key].get("target_status","UNMEASURED")
            report["goals"]["energy"]=metrics["energy_j"]["status"]
        write_report(path,report)
        for case,blob in cases:
            n=args.pairs if case["representative"] or args.all_pairs else 1
            row={"id":case["id"],"source":case["source"],"category":case["category"],
                 "scale":case.get("scale"),"input_sha256":sha256(blob),"pairs":n,
                 "warmup":[],"raw":{"base":[],"candidate":[]}}
            with tempfile.TemporaryDirectory(prefix="nodes-corpus-input-") as directory:
                input_path=Path(directory)/"input.morph"
                case_path=Path(directory)/"case.json"
                input_path.write_bytes(blob)
                case_path.write_text(json.dumps(case,ensure_ascii=False),encoding="utf-8")
                def sample(i):
                    return measure(built[i][0],roots[i],input_path,case_path,case,args.timeout)
                if n>1:
                    row["warmup"]=[sample(i) for i in range(2)]
                sides=[row["raw"]["base"],row["raw"]["candidate"]]
                for pair in range(n):
                    for i in ((0,1) if pair%2==0 else (1,0)):
                        sides[i].append(sample(i))
                row.update(evaluate_pairs(case,sides))
                if any(x["status"]!="PASS" for x in row["warmup"]):
                    row["status"]="FAILED_WARMUP"
            report["cases"].append(row)
            write_report(path,report)
            print(case["id"],row["status"],flush=True)
        counts={}
        for row in report["cases"]:
            counts[row["status"]]=counts.get(row["status"],0)+1
        report["case_counts"]=counts
        bad=any(k not in ("PASS_MEASURED_SUBSET","SMOKE_ONLY","INCONCLUSIVE") for k in counts)
        desktop_statuses={x["status"] for x in report.get("desktop",{}).get("metrics",{}).values()}
        bad=bad or "REGRESSION" in desktop_statuses
        report["status"]=("FAIL" if bad else "INCONCLUSIVE" if "INCONCLUSIVE" in counts or
                          "INCONCLUSIVE" in desktop_statuses else "PASS_MEASURED_SUBSET_ONLY")
        write_report(path,report)
        return 1 if bad else 2 if report["status"]=="INCONCLUSIVE" else 0
    except Exception as e:
        report["error"]=repr(e)
        write_report(path,report)
        raise


class ContractTests(unittest.TestCase):
    def test_injected_regression(self):
        self.assertEqual(compare_metric([10]*7,[14]*7,1.)["status"],"REGRESSION")
    def test_jitter(self):
        self.assertEqual(compare_metric([10]*7,[10,11,9,10,11,10,10],1.)["status"],"PASS")
        self.assertEqual(compare_metric([10]*7,[14,14,14,14,10,10,10],1.)["status"],"INCONCLUSIVE")
    def test_single_not_a_gate(self):
        self.assertEqual(compare_metric([10],[100],1.)["status"],"INSUFFICIENT_REPEATS")
    def test_tail(self):
        self.assertEqual(quantiles([1,2,3,4,5,6,7])["p95"],7)
    def test_invalid(self):
        for a,b in (([1]*7,[1]*6),([0]*7,[1]*7),([float("nan")]*7,[1]*7)):
            with self.assertRaises(ValueError):
                compare_metric(a,b,1.)
    def test_geometry(self):
        self.assertTrue(same({"point":[1.0,2.]},{"point":[1.000000001,2.]}))
        self.assertFalse(same({"triangles":2},{"triangles":3}))
        self.assertFalse(same({"ordered_fingerprint":"a"},{"ordered_fingerprint":"b"}))
        self.assertFalse(same({"branches":[[0]]},{"branches":[[1]]}))
    def test_speed_goal(self):
        self.assertEqual(compare_metric([100]*7,[9]*7,1.)["goal_10x"],"MET")
        self.assertEqual(compare_metric([100]*7,[9]*4+[11]*3,1.)["goal_10x"],"NOT_MET")


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--self-test",action="store_true")
    p.add_argument("--check-manifest",type=Path)
    p.add_argument("--base",type=Path)
    p.add_argument("--candidate",type=Path)
    p.add_argument("--base-sha")
    p.add_argument("--candidate-sha")
    p.add_argument("--output",type=Path)
    p.add_argument("--pairs",type=int,default=7)
    p.add_argument("--all-pairs",action="store_true")
    p.add_argument("--timeout",type=int,default=120)
    p.add_argument("--environment",choices=("hosted_ci","physical_windows","local"),default="local")
    p.add_argument("--conditions",default="not recorded")
    p.add_argument("--desktop-evidence",type=Path)
    args=p.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner(verbosity=2).run(
            unittest.defaultTestLoader.loadTestsFromTestCase(ContractTests)).wasSuccessful() else 1
    if args.check_manifest:
        print(f"{len(inventory(args.check_manifest.resolve()))} pinned/editable corpus entries")
        return 0
    require(all((args.base,args.candidate,args.base_sha,args.candidate_sha,args.output)),
            "base/candidate checkouts, exact SHAs, and new output directory are required")
    return compare(args)


if __name__=="__main__":
    raise SystemExit(main())
