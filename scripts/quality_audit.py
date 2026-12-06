#!/usr/bin/env python3
"""Opt-in, process-isolated release CLI quality audit (standard library only)."""
import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import random
import signal
import statistics
import struct
import subprocess
import tempfile
import time


def dump(p, obj):
    p.write_text(json.dumps(obj, indent=2, ensure_ascii=False, allow_nan=False)+"\n", encoding="utf-8")


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def run(cli, args, cwd, timeout):
    cmd = [str(cli), *map(str, args)]
    with tempfile.TemporaryDirectory() as temp:
        rss = Path(temp)/"rss"
        if platform.system() == "Linux" and Path("/usr/bin/time").is_file():
            cmd = ["/usr/bin/time", "-q", "-f", "%M", "-o", str(rss), *cmd]
        start = time.perf_counter()
        p = subprocess.Popen(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             env={**os.environ, "RAYON_NUM_THREADS":"1"}, start_new_session=os.name=="posix")
        try:
            stdout, stderr = p.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            if os.name == "posix":
                os.killpg(p.pid, signal.SIGKILL)
            else:
                p.kill()
            p.communicate()
            return {"status":"timeout", "wall_ms":(time.perf_counter()-start)*1000, "peak_rss_kib":None}, None
        row = {"wall_ms":(time.perf_counter()-start)*1000, "peak_rss_kib":None, "exit_code":p.returncode}
        if rss.is_file() and rss.read_text().strip().isdigit():
            row["peak_rss_kib"] = int(rss.read_text().strip())
        try:
            reply = json.loads(stdout)
        except (ValueError, UnicodeError):
            reply = None
        if p.returncode==0 and isinstance(reply,dict) and reply.get("ok") is True:
            row["status"] = "ok"
        elif p.returncode==1 and isinstance(reply,dict) and reply.get("ok") is False:
            row.update(status="rejected", error=reply.get("error"))
        else:
            row.update(status="abnormal_exit", stdout_tail=stdout.decode("utf-8","replace")[-2000:], stderr_tail=stderr.decode("utf-8","replace")[-2000:])
        return row, reply


def node(i, kind, params=None, inputs=None):
    return dict(id=i, kind=kind, name=kind, position=[0,0], params=params or {}, inputs=inputs or {}, preview=False)


def project(nodes):
    return dict(schema_version=1,name="quality audit",graph=dict(nodes=nodes,next_id=len(nodes)),pan=[0,0],zoom=1)


def cases(seed, count):
    rng=random.Random(seed)
    for i in range(count):
        w,d,h=[rng.randint(2,100)/2 for _ in range(3)]
        box=dict(width=w,depth=d,height=h)
        v=w*d*h
        yield f"box-{i:03d}", [node(0,"exact_box",box),node(1,"exact_volume",inputs={"brep":0})], [(1,v)], [0], []
        if i<4:
            yield f"boolean-{i:03d}", [node(0,"exact_box",box),node(1,"exact_move",{"x":w/2},{"brep":0}),node(2,"exact_union",inputs={"brep":0,"other":1}),node(3,"exact_volume",inputs={"brep":2}),node(4,"exact_difference",inputs={"brep":0,"other":1}),node(5,"exact_volume",inputs={"brep":4}),node(6,"exact_intersection",inputs={"brep":0,"other":1}),node(7,"exact_volume",inputs={"brep":6})], [(3,1.5*v),(5,.5*v),(7,.5*v)], [2,4,6], []
        n=rng.randint(4,8)
        yield f"nurbs-{i:03d}", [node(0,"series",dict(start=0,step=w,count=n)),node(1,"point",inputs={"x":0}),node(2,"curve_nurbs",{"degree":3},{"points":1}),node(3,"curve_length",inputs={"curve":2})], [(3,(n-1)*w)], [], []
        yield f"tree-{i:03d}", [node(0,"series",{"count":n}),node(1,"graft",inputs={"geometry":0}),node(2,"flatten",inputs={"geometry":1})], [], [], [(1,n,n),(2,1,n)]
    yield "fillet-single", [node(0,"exact_box",dict(width=10,depth=10,height=10)),node(1,"exact_fillet",dict(edge=0,radius=1),{"brep":0}),node(2,"exact_volume",inputs={"brep":1})], [], [1], []
    for n in (1000,10000):
        yield f"chain-{n}", [node(0,"number",{"value":1})]+[node(i,"add",{"b":1},{"a":i-1}) for i in range(1,n)], [(n-1,n)], [], []


def audit(cli,path,cwd,timeout,numbers=(),closed=(),trees=()):
    rows,snapshots=[],[]
    for _ in range(2):
        row,reply=run(cli,["evaluate",path],cwd,timeout)
        rows.append(row)
        if row["status"]=="ok":
            e=reply["result"]["evaluation"]
            row["evaluation_ms"]=e["elapsed_ms"]
            snapshots.append({n["node_id"]:{k:n[k] for k in ("kind","disabled","data")} for n in e["nodes"]})
    checks=[]
    try:
        if snapshots:
            s=snapshots[0]
            for i,expected in numbers:
                actual=s[i]["data"]["preview"][0]["value"]
                checks.append(dict(node=i,metric="number",actual=actual,expected=expected,absolute_error=abs(actual-expected),relative_error=abs(actual-expected)/max(abs(expected),1e-300),passed=math.isclose(actual,expected,rel_tol=1e-8,abs_tol=1e-9)))
            for i in closed:
                actual=s[i]["data"]["preview"][0].get("closed")
                checks.append(dict(node=i,metric="closed",actual=actual,expected=True,passed=actual is True))
            for i,b,n in trees:
                actual=[s[i]["data"][k] for k in ("branch_count","item_count")]
                checks.append(dict(node=i,metric="tree_counts",actual=actual,expected=[b,n],passed=actual==[b,n]))
    except (KeyError, IndexError, TypeError, ValueError, OverflowError) as exc:
        checks.append(dict(metric="oracle_schema",passed=False,error=str(exc)))
    equal=snapshots[0]==snapshots[1] if len(snapshots)==2 else None
    status="pass" if equal is True and all(c["passed"] for c in checks) else "oracle_or_repeat_failure" if equal is not None else "not_verified"
    if all(r["status"]=="rejected" and (r.get("error") or {}).get("message")=="untrusted graph contains an executable or unsupported node" for r in rows):
        status="cli_policy_rejected" if not (numbers or closed or trees) else "not_verified"
    return dict(input_sha256=sha(path),status=status,preview_repeat_equal=equal,checks=checks,runs=rows)


def stl_measure(path):
    data=path.read_bytes()
    count=struct.unpack_from("<I",data,80)[0]
    if count==0 or len(data)!=84+50*count:
        raise ValueError("invalid binary STL size")
    edges=Counter()
    volume=0.0
    for i in range(count):
        t=struct.unpack_from("<12fH",data,84+50*i)
        a,b,c=[tuple(t[j:j+3]) for j in (3,6,9)]
        if not all(math.isfinite(x) for point in (a,b,c) for x in point) or len({a,b,c})!=3:
            raise ValueError("invalid triangle")
        volume+=(a[0]*(b[1]*c[2]-b[2]*c[1])+a[1]*(b[2]*c[0]-b[0]*c[2])+a[2]*(b[0]*c[1]-b[1]*c[0]))/6
        for x,y in ((a,b),(b,c),(c,a)):
            edges[x,y]+=1
    closed=all(n==1 and edges[y,x]==1 for (x,y),n in edges.items())
    return dict(triangles=count,oriented_edge_closed=closed,signed_volume=volume)


def io_cases(cli,fixtures,cwd,timeout,seed):
    path=fixtures/"mesh-box.morph"
    dump(path,project([node(0,"box",dict(width=20,depth=10,height=12)),node(1,"output",inputs={"geometry":0})]))
    rows,outputs,checks=[],[],[]
    for i in range(2):
        dest=fixtures/f"box-{i}.stl"
        row,_=run(cli,["export-stl",path,dest],cwd,timeout)
        rows.append(row)
        if row["status"]=="ok":
            try:
                m=stl_measure(dest)
                outputs.append(sha(dest))
                checks.append(dict(**m,expected_volume=2400,absolute_error=abs(abs(m["signed_volume"])-2400),passed=m["triangles"]==12 and m["oriented_edge_closed"] and math.isclose(m["signed_volume"],2400,rel_tol=1e-8)))
            except (OSError,ValueError,struct.error) as exc:
                checks.append(dict(passed=False,error=str(exc)))
    passed=len(outputs)==2 and outputs[0]==outputs[1] and all(c["passed"] for c in checks)
    yield "stl/box",dict(input_sha256=sha(path),status="pass" if passed else "not_verified",checks=checks,output_sha256=outputs,runs=rows)
    rng=random.Random(seed^0xBAD)
    original=path.read_bytes()
    for i in range(8):
        bad=fixtures/f"truncated-{i}.morph"
        # Remove the final closing brace at minimum; all prefixes are invalid JSON.
        bad.write_bytes(original[:rng.randrange(1,len(original.rstrip()))])
        row,_=run(cli,["evaluate",bad],cwd,timeout)
        yield f"malformed/truncated-{i}",dict(input_sha256=sha(bad),status="expected_rejection" if row["status"]=="rejected" else "unexpected_result",runs=[row])


def summarize(entries):
    rows=[r for c in entries for r in c["runs"]]
    good=[r for r in rows if r["status"]=="ok"]
    def quantiles(key):
        x=sorted(r[key] for r in good if r.get(key) is not None)
        return dict(n=len(x),p50=statistics.median(x),p95=x[math.ceil(.95*len(x))-1],p99=x[math.ceil(.99*len(x))-1],maximum=x[-1]) if x else None
    return dict(case_status=dict(Counter(c["status"] for c in entries)),process_status=dict(Counter(r["status"] for r in rows)),process_count=len(rows),wall_ms=quantiles("wall_ms"),evaluation_ms=quantiles("evaluation_ms"),peak_rss_kib=quantiles("peak_rss_kib"))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("cli","examples","output"):
        p.add_argument("--"+name,type=Path,required=True)
    p.add_argument("--source-sha",required=True,help="Caller-supplied build source SHA")
    p.add_argument("--seed",type=int,default=20261206)
    p.add_argument("--count",type=int,default=8)
    p.add_argument("--timeout",type=float,default=5)
    a=p.parse_args()
    if not (1<=a.count<=100 and 0<a.timeout<=300):
        p.error("count 1..100 and timeout (0,300] required")
    cli,examples,out=(a.cli.resolve(),a.examples.resolve(),a.output.resolve())
    if not cli.is_file() or not examples.is_dir():
        p.error("CLI and examples must exist")
    out.mkdir(parents=True,exist_ok=False)
    fixtures=out/"fixtures"
    fixtures.mkdir()
    report=dict(source_sha_claimed=a.source_sha,cli_sha256=sha(cli),seed=a.seed,platform=platform.platform(),python=platform.python_version(),logical_cpus=os.cpu_count(),timeout_s=a.timeout,rayon_threads=1,cases={})
    for name,nodes,numbers,closed,trees in cases(a.seed,a.count):
        path=fixtures/(name+".morph")
        dump(path,project(nodes))
        report["cases"][name]=audit(cli,path,examples.parent,a.timeout,numbers,closed,trees)
        dump(out/"report.json",report)
    for path in sorted(examples.rglob("*.morph")):
        name="sample/"+path.relative_to(examples).as_posix()
        report["cases"][name]=audit(cli,path,examples.parent,a.timeout)
        dump(out/"report.json",report)
    for i,path in enumerate(sorted(examples.rglob("*.ghx"))):
        name="ghx/"+path.relative_to(examples).as_posix()
        dest=fixtures/f"ghx-{i}.morph"
        row,_=run(cli,["convert-ghx",path,dest],examples.parent,a.timeout)
        result=dict(input_sha256=sha(path),status="not_verified",runs=[row])
        if row["status"]=="ok":
            follow=audit(cli,dest,examples.parent,a.timeout)
            result.update(status=follow["status"],roundtrip=follow,runs=[row]+follow["runs"])
        report["cases"][name]=result
    for name,result in io_cases(cli,fixtures,examples.parent,a.timeout,a.seed):
        report["cases"][name]=result
    report["summary"]=summarize(list(report["cases"].values()))
    families={name.split("/")[0] if "/" in name else name.split("-")[0] for name in report["cases"]}
    report["families"]={family:summarize([c for name,c in report["cases"].items() if (name.split("/")[0] if "/" in name else name.split("-")[0])==family]) for family in sorted(families)}
    dump(out/"report.json",report)
    print(json.dumps(report["summary"]))


if __name__=="__main__":
    main()
