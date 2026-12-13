"""Independent openNURBS-based free geometry and mixed scene audit.
Fixture geometry is original and may be redistributed under MIT OR Apache-2.0.
No Rhino runtime, no copied Rhino user files, no product metadata injection.
"""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import subprocess
import sys

CASES = {
    "point": ("point",),
    "curve": ("curve",),
    "surface": ("surface",),
    "mesh_control": ("mesh",),
    "mixed_mesh": ("point", "curve", "surface", "mesh"),
    "mixed_brep": ("point", "curve", "surface", "brep"),
}
TOL = 1e-5
MESH_VERTICES = [(31, 2, -3), (35, 2, -3), (31, 8, -3)]
BOX = [(41, 2, -3), (51, 22, 27)]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def near(actual, expected):
    return (len(actual) == len(expected) and
            all(math.isfinite(x) and abs(x-y) <= TOL
                for x, y in zip(actual, expected)))


def xyz(p):
    return (p.X, p.Y, p.Z)


def param(d, t):
    return d.T0 + t * (d.T1 - d.T0)


def kind(r, g):
    for name, cls in (("point", r.Point), ("curve", r.Curve),
                      ("surface", r.Surface), ("mesh", r.Mesh),
                      ("brep", r.Brep)):
        if isinstance(g, cls):
            return name
    return type(g).__name__


def fingerprint(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def arc(r, z):
    return r.Arc(r.Point3d(0, 0, z), 10, math.pi / 2).ToNurbsCurve()


def make(r, path, version, kinds):
    m = r.File3dm()
    m.Settings.ModelUnitSystem = r.UnitSystem.Millimeters
    for k in kinds:
        a = r.ObjectAttributes()
        a.Name = k
        if k == "point":
            m.Objects.AddPoint(r.Point3d(-2.125, 3.25, 7.5), a)
        elif k == "curve":
            m.Objects.AddCurve(arc(r, 0), a)
        elif k == "surface":
            g = r.NurbsSurface.CreateRuledSurface(arc(r, 0), arc(r, 5))
            require(g is not None and g.IsValid, "ruled NURBS construction")
            # Generic Add stores the native standalone surface, not a mesh.
            m.Objects.Add(g, a)
        elif k == "mesh":
            g = r.Mesh()
            for p in MESH_VERTICES:
                g.Vertices.Add(*p)
            g.Faces.AddFace(0, 1, 2)
            m.Objects.AddMesh(g, a)
        elif k == "brep":
            g = r.Brep.CreateFromBoundingBox(
                r.BoundingBox(*(r.Point3d(*p) for p in BOX)))
            require(g is not None and g.IsValid, "box construction")
            m.Objects.AddBrep(g, a)
    require(m.Write(str(path), version), "fixture write failed")


def inspect(r, path):
    m = r.File3dm.Read(str(path))
    require(m is not None, "openNURBS reference reader failed")
    require(m.Settings.ModelUnitSystem == r.UnitSystem.Millimeters, "units changed")
    objects = []
    for obj in m.Objects:
        g = obj.Geometry
        k = kind(r, g)
        box = g.GetBoundingBox()
        entry = {"kind": k, "valid": bool(g.IsValid),
                 "bbox": [*xyz(box.Min), *xyz(box.Max)]}
        if k == "point":
            entry["position"] = xyz(g.Location)
        elif k == "curve" and isinstance(g, r.NurbsCurve):
            entry["degree"] = g.Degree
            entry["rational"] = bool(g.IsRational)
            entry["samples"] = [xyz(g.PointAt(param(g.Domain, t)))
                                for t in (0, .25, .5, .75, 1)]
        elif k == "surface" and isinstance(g, r.NurbsSurface):
            entry["orders"] = [g.OrderU, g.OrderV]
            entry["rational"] = bool(g.IsRational)
            entry["samples"] = [xyz(g.PointAt(param(g.Domain(0), u),
                                              param(g.Domain(1), v)))
                                for u, v in ((0, 0), (.5, .5), (1, 1))]
        elif k == "mesh":
            entry["vertices"] = [xyz(p) for p in g.Vertices]
            entry["faces"] = [list(f) for f in g.Faces]
        elif k == "brep":
            entry.update(faces=len(g.Faces), edges=len(g.Edges), solid=bool(g.IsSolid))
        objects.append(entry)
    return {"sha256": fingerprint(path), "objects": objects}


def check_source(result, kinds):
    objects = result["objects"]
    require(Counter(x["kind"] for x in objects) == Counter(kinds),
            "source object type/count mismatch")
    for x in objects:
        require(x["valid"], "source invalid: " + x["kind"])
        k = x["kind"]
        if k == "point":
            require(near(x["position"], (-2.125, 3.25, 7.5)), "point mismatch")
        elif k == "curve":
            require(x.get("degree") == 2 and x.get("rational"), "not rational quadratic")
            p = x["samples"]
            require(near(p[0], (10, 0, 0)) and near(p[-1], (0, 10, 0)),
                    "arc endpoints")
            require(all(near((math.hypot(a, b), c), (10, 0)) for a, b, c in p),
                    "arc radius")
        elif k == "surface":
            require(x.get("orders") == [3, 2] and x.get("rational"),
                    "not rational quadratic/linear surface")
            p = x["samples"]
            require(near(p[0], (10, 0, 0)) and near(p[-1], (0, 10, 5)),
                    "surface corners")
            require(near(p[1], (math.sqrt(50), math.sqrt(50), 2.5)),
                    "surface midpoint")
        elif k == "mesh":
            require(near(x["bbox"], (31, 2, -3, 35, 8, -3)), "mesh bounds")
            require(len(x["vertices"]) == 3 and len(x["faces"]) == 1, "mesh topology")
        elif k == "brep":
            require(x["solid"] and x["faces"] == 6 and x["edges"] == 12,
                    "box topology")
            require(near(x["bbox"], [*BOX[0], *BOX[1]]), "box bounds")


def compare(source, outputs):
    """Return separate object-level fidelity results per product route."""
    outcomes = {}
    for route, result in outputs.items():
        observed = [] if result is None else result["objects"]
        fields = {}
        for item in source["objects"]:
            k = item["kind"]
            same = [o for o in observed if o["kind"] == k]
            if len(same) != 1:
                fields[k] = "missing" if not same else "ambiguous"
                continue
            o = same[0]
            ok = o["valid"] and near(o["bbox"], item["bbox"])
            if k == "mesh":
                ok = (ok and len(o["vertices"]) == len(item["vertices"])
                      and all(near(a, b) for a, b in zip(o["vertices"], item["vertices"]))
                      and o["faces"] == item["faces"])
            elif k == "brep":
                ok = ok and all(o[f] == item[f] for f in ("faces", "edges", "solid"))
            elif k == "point":
                ok = ok and near(o["position"], item["position"])
            elif k in ("curve", "surface"):
                keys = ("degree", "rational") if k == "curve" else ("orders", "rational")
                ok = (ok and all(f in o and o[f] == item.get(f) for f in keys)
                      and len(o.get("samples", [])) == len(item["samples"])
                      and all(near(a, b) for a, b in zip(o["samples"], item["samples"])))
            fields[k] = "preserved_sampled" if ok else "changed"
        # Never classify a subset, invalid file or extra objects as full fidelity.
        complete = (bool(fields) and all(v == "preserved_sampled" for v in fields.values())
                    and len(observed) == len(source["objects"]))
        outcomes[route] = {"fields": fields, "full_sampled_fidelity": complete,
                           "observed_count": len(observed)}
    return outcomes


def self_test():
    assert near([1], [1]) and not near([float("nan")], [1])
    point = {"kind": "point", "valid": True, "bbox": [0]*6, "position": [0]*3}
    assert compare({"objects": [point]}, {"mesh": None})["mesh"]["fields"]["point"] == "missing"
    assert compare({"objects": [point]}, {"mesh": {"objects": [point]}})["mesh"]["full_sampled_fidelity"]
    assert not compare({"objects": [point]}, {"mesh": {"objects": [point, point]}})["mesh"]["full_sampled_fidelity"]


def run(args):
    import rhino3dm as r
    require(r.__version__ == "8.17.0", "wrong reference library version")
    sha = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    require(sha == args.sha, "checkout SHA mismatch")
    args.output.mkdir(parents=True, exist_ok=False)
    report = {"head_sha": sha, "reference": "rhino3dm " + r.__version__,
              "rhino_application_tested": False, "cases": [], "audit_errors": []}
    try:
        for version in (7, 8):
            for case, kinds in CASES.items():
                entry = {"archive_version": version, "case": case}
                report["cases"].append(entry)
                try:
                    path = args.output / f"a{version}0-{case}.3dm"
                    outdir = args.output / f"a{version}0-{case}-nodes"
                    make(r, path, version, kinds)
                    src = inspect(r, path)
                    entry["source"] = src
                    check_source(src, kinds)
                    run = subprocess.run([str(args.probe.resolve()), str(path), str(outdir)],
                                         capture_output=True, text=True, timeout=60, check=False)
                    entry["probe_exit"] = run.returncode
                    entry["probe_stderr"] = run.stderr
                    require(run.returncode == 0, "NODES probe failed")
                    entry["probe"] = json.loads(run.stdout)
                    outputs = {}
                    for route in ("mesh", "brep"):
                        target = outdir / (route + ".3dm")
                        outputs[route] = inspect(r, target) if target.exists() else None
                    entry["outputs"] = outputs
                    entry["fidelity"] = compare(src, outputs)
                    entry["status"] = ("sampled_preserved" if any(
                        x["full_sampled_fidelity"] for x in entry["fidelity"].values())
                        else "not_preserved")
                    if case == "mesh_control":
                        require(entry["fidelity"]["mesh"]["full_sampled_fidelity"],
                                "mesh positive control failed")
                    if case in ("point", "curve", "surface"):
                        require(not any(outputs.values()), "free-geometry support changed; review")
                        require(all(entry["probe"][route]["import"] == "rejected"
                                    for route in ("mesh", "brep")), "unexpected import result")
                    if case == "mixed_mesh":
                        require(entry["fidelity"]["mesh"]["fields"]["mesh"] == "preserved_sampled",
                                "mixed mesh positive subset failed")
                        require(entry["status"] == "not_preserved", "review new mixed support")
                except Exception as exc:
                    entry["error"] = str(exc)
                    entry["status"] = "audit_error"
                    report["audit_errors"].append(f"{version}/{case}: {exc}")
    finally:
        report["counts"] = dict(Counter(x.get("status", "incomplete") for x in report["cases"]))
        (args.output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False),
                                                encoding="utf-8")
        print(json.dumps(report["counts"]))
    # CI verifies the audit and positive controls, not complete format fidelity.
    # Strict mode also fails when expected baseline loss is present.
    return 1 if report["audit_errors"] or (args.strict and
               report["counts"].get("not_preserved", 0)) else 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--self-test", action="store_true")
    p.add_argument("--sha")
    p.add_argument("--probe", type=Path)
    p.add_argument("--output", type=Path)
    p.add_argument("--strict", action="store_true")
    args = p.parse_args()
    self_test()
    if args.self_test:
        return 0
    if not args.sha or args.probe is None or args.output is None:
        p.error("--sha, --probe and --output are required")
    return run(args)


if __name__ == "__main__":
    sys.exit(main())
