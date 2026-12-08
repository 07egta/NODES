"""Independent Rhino 3DM attribute oracle; requires rhino3dm==8.17.0 for real files."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
UNITS = {"Millimeters": 1.0, "Centimeters": 10.0, "Meters": 1000.0, "Inches": 25.4}
BBOX = [-25.4, 0.0, 12.7, 25.4, 76.2, 114.3]
TOL_MM = 1e-4
LAYER = "検証_Layer"
NAME = "試験_Object_01"
LAYER_RGB = [17, 81, 143]
OBJECT_RGB = [203, 31, 59]
MAT_RGB = [73, 123, 41]
MATERIAL = {"name": "検証_Material", "diffuse_rgb": MAT_RGB, "transparency": 0.25}


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def rgb(color):
    return list(color)[:3]


def close(a, b, tol):
    return (len(a) == len(b)
            and all(math.isfinite(x) and math.isfinite(y) and abs(x-y) <= tol
                    for x, y in zip(a, b)))


def compare(expected, observed):
    """Units and physical bounds are independent; missing values never match by default."""
    result = {}
    for key, value in expected.items():
        actual = observed.get(key)
        if key == "bbox_mm":
            ok = isinstance(actual, list) and close(value, actual, TOL_MM)
        elif key == "material":
            ok = (isinstance(actual, dict)
                  and actual.get("name") == value["name"]
                  and actual.get("diffuse_rgb") == value["diffuse_rgb"]
                  and isinstance(actual.get("transparency"), (float, int))
                  and abs(actual["transparency"] - value["transparency"]) <= 1e-8)
        else:
            ok = key in observed and actual == value
        result[key] = {"status": "preserved" if ok else (
            "missing" if actual is None else "changed"), "expected": value, "observed": actual}
    return result


def expected(kind, unit, from_layer):
    return {"object_count": 1, "geometry_kind": kind, "bbox_mm": BBOX,
            "unit": unit, "name": NAME, "layer": LAYER, "layer_rgb": LAYER_RGB,
            "color_source": "layer" if from_layer else "object",
            "effective_rgb": LAYER_RGB if from_layer else OBJECT_RGB,
            "material_source": "object", "material": MATERIAL}


def fixture(r, path, kind, unit, from_layer):
    model = r.File3dm()
    model.Settings.ModelUnitSystem = getattr(r.UnitSystem, unit)
    layer = r.Layer()
    layer.Name = LAYER
    layer.Color = (*LAYER_RGB, 255)
    li = model.Layers.Add(layer)
    if li is None:
        li = next((entry.Index for entry in model.Layers if entry.Name == LAYER), -1)
    if li < 0:
        raise RuntimeError("cannot add layer")
    mat = r.Material()
    mat.Name = MATERIAL["name"]
    mat.DiffuseColor = (*MAT_RGB, 255)
    mat.Transparency = MATERIAL["transparency"]
    # The 8.x table API returns an index; tolerate a void-returning binding
    # only for this new, previously empty material table.
    before = len(model.Materials)
    mi = model.Materials.Add(mat)
    if mi is None:
        mi = 0 if before == 0 and len(model.Materials) == 1 else -1
    if mi < 0:
        raise RuntimeError("cannot add material")
    a = r.ObjectAttributes()
    a.Name, a.LayerIndex = NAME, li
    a.ObjectColor = (*OBJECT_RGB, 255)
    a.ColorSource = (r.ObjectColorSource.ColorFromLayer if from_layer
                     else r.ObjectColorSource.ColorFromObject)
    a.MaterialIndex = mi
    a.MaterialSource = r.ObjectMaterialSource.MaterialFromObject
    lo = [x / UNITS[unit] for x in BBOX[:3]]
    hi = [x / UNITS[unit] for x in BBOX[3:]]
    if kind == "brep":
        geometry = r.Brep.CreateFromBoundingBox(
            r.BoundingBox(r.Point3d(*lo), r.Point3d(*hi)))
        if geometry is None or not geometry.IsValid:
            raise RuntimeError("invalid reference box")
        model.Objects.AddBrep(geometry, a)
    else:
        x, y, z = lo
        X, Y, Z = hi
        geometry = r.Mesh()
        for p in [(x,y,z), (X,y,z), (X,Y,z), (x,Y,z),
                  (x,y,Z), (X,y,Z), (X,Y,Z), (x,Y,Z)]:
            geometry.Vertices.Add(*p)
        for f in [(0,2,1),(0,3,2),(4,5,6),(4,6,7),
                  (0,1,5),(0,5,4),(1,2,6),(1,6,5),
                  (2,3,7),(2,7,6),(3,0,4),(3,4,7)]:
            geometry.Faces.AddFace(*f)
        if not geometry.IsValid:
            raise RuntimeError("invalid reference mesh")
        model.Objects.AddMesh(geometry, a)
    if not model.Write(str(path), 7):
        raise RuntimeError("reference archive write failed")


def inspect(r, path):
    model = r.File3dm.Read(str(path))
    if model is None:
        raise RuntimeError("reference reader rejected archive")
    unit = next((u for u in UNITS if model.Settings.ModelUnitSystem ==
                 getattr(r.UnitSystem, u)), None)
    objects = list(model.Objects)
    result = {"unit": unit, "object_count": len(objects)}
    # A unique object is required for attribution; do not match by name or table index.
    if len(objects) != 1:
        return result
    obj = objects[0]
    a, g = obj.Attributes, obj.Geometry
    result["geometry_kind"] = ("mesh" if isinstance(g, r.Mesh) else
                               "brep" if isinstance(g, r.Brep) else type(g).__name__)
    if not g.IsValid:
        raise RuntimeError("invalid geometry in archive")
    box = g.GetBoundingBox()
    if unit is not None:
        result["bbox_mm"] = [v * UNITS[unit] for p in (box.Min, box.Max)
                             for v in (p.X, p.Y, p.Z)]
        if not all(math.isfinite(v) for v in result["bbox_mm"]):
            raise RuntimeError("nonfinite physical bounds")
    result["name"] = a.Name or None
    layer = model.Layers.FindIndex(a.LayerIndex) if a.LayerIndex >= 0 else None
    result["layer"] = layer.Name if layer else None
    result["layer_rgb"] = rgb(layer.Color) if layer else None
    result["color_source"] = next((name for name, value in (
        ("object", r.ObjectColorSource.ColorFromObject),
        ("layer", r.ObjectColorSource.ColorFromLayer),
        ("material", r.ObjectColorSource.ColorFromMaterial))
        if a.ColorSource == value), str(a.ColorSource))
    result["material_source"] = ("object" if a.MaterialSource ==
        r.ObjectMaterialSource.MaterialFromObject else "layer" if a.MaterialSource ==
        r.ObjectMaterialSource.MaterialFromLayer else str(a.MaterialSource))
    mi = (a.MaterialIndex if result["material_source"] == "object" else
          layer.RenderMaterialIndex if result["material_source"] == "layer" and layer else -1)
    mat = model.Materials[mi] if 0 <= mi < len(model.Materials) else None
    result["material"] = ({"name": mat.Name, "diffuse_rgb": rgb(mat.DiffuseColor),
                           "transparency": mat.Transparency} if mat else None)
    result["effective_rgb"] = (rgb(a.ObjectColor) if result["color_source"] == "object" else
        result["layer_rgb"] if result["color_source"] == "layer" else
        result["material"]["diffuse_rgb"] if result["color_source"] == "material"
        and result["material"] else None)
    return result


def all_preserved(fields):
    return bool(fields) and all(v["status"] == "preserved" for v in fields.values())


class ComparisonTests(unittest.TestCase):
    def test_exact(self):
        e = expected("mesh", "Inches", False)
        self.assertTrue(all_preserved(compare(e, dict(e))))

    def test_units_not_geometry(self):
        e = expected("brep", "Inches", True)
        o = dict(e, unit="Millimeters")
        result = compare(e, o)
        self.assertEqual(result["unit"]["status"], "changed")
        self.assertEqual(result["bbox_mm"]["status"], "preserved")

    def test_geometry_not_units(self):
        e = expected("mesh", "Millimeters", False)
        o = dict(e, bbox_mm=[x * 25.4 for x in BBOX])
        self.assertEqual(compare(e, o)["bbox_mm"]["status"], "changed")

    def test_missing_and_wrong_material(self):
        e = expected("mesh", "Millimeters", False)
        o = dict(e, material=None, name=None)
        self.assertEqual(compare(e, o)["material"]["status"], "missing")
        self.assertEqual(compare(e, o)["name"]["status"], "missing")
        o["material"] = dict(MATERIAL, transparency=0.5)
        self.assertEqual(compare(e, o)["material"]["status"], "changed")

    def test_source_policy_and_invalid_bounds(self):
        e = expected("mesh", "Meters", True)
        o = dict(e, color_source="object", bbox_mm=[float("nan")] * 6)
        result = compare(e, o)
        self.assertEqual(result["effective_rgb"]["status"], "preserved")
        self.assertEqual(result["color_source"]["status"], "changed")
        self.assertEqual(result["bbox_mm"]["status"], "changed")


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("mode", choices=["generate", "run", "self-test"])
    ap.add_argument("--out", type=Path, help="new directory outside the checkout")
    args = ap.parse_args()
    if args.mode == "self-test":
        return 0 if unittest.TextTestRunner(verbosity=2).run(
            unittest.defaultTestLoader.loadTestsFromTestCase(ComparisonTests)).wasSuccessful() else 2
    if args.out is None:
        ap.error("--out is required")
    out = args.out.resolve()
    if out == ROOT or ROOT in out.parents:
        ap.error("--out must be outside the checkout")
    import rhino3dm as r
    if r.__version__ != "8.17.0":
        ap.error("use rhino3dm==8.17.0")
    sha = git("rev-parse", "HEAD")
    if git("status", "--porcelain", "--untracked-files=no"):
        ap.error("tracked checkout must be clean for SHA-bound evidence")
    out.mkdir(parents=True, exist_ok=False)
    report = {"source_sha": sha, "oracle_version": r.__version__, "mode": args.mode,
              "bbox_tolerance_mm": TOL_MM, "cases": []}
    for kind in ("mesh", "brep"):
        for unit in UNITS:
            for from_layer in (False, True):
                case_id = f"{kind}-{unit}-{'layer' if from_layer else 'object'}"
                src, dst = out / f"{case_id}.3dm", out / f"{case_id}-nodes.3dm"
                e = expected(kind, unit, from_layer)
                case = {"id": case_id, "expected": e, "status": "not_run"}
                report["cases"].append(case)
                try:
                    fixture(r, src, kind, unit, from_layer)
                    case["input_sha256"] = sha256(src)
                    case["reference_control"] = compare(e, inspect(r, src))
                    if not all_preserved(case["reference_control"]):
                        case["status"] = "invalid_fixture"
                        continue
                except Exception as exc:
                    case.update(status="invalid_fixture", error=str(exc))
                    continue
                if args.mode == "generate":
                    case["status"] = "reference_validated"
                    continue
                try:
                    proc = subprocess.run(["cargo", "run", "--locked", "--example",
                        "rhino_attribute_roundtrip", "--", kind, str(src), str(dst)],
                        cwd=ROOT, capture_output=True, timeout=1800, check=False)
                    log = out / f"{case_id}.log"
                    log.write_bytes(proc.stdout + b"\n--- stderr ---\n" + proc.stderr)
                    case.update(returncode=proc.returncode, log_sha256=sha256(log))
                    if proc.returncode != 0 or not dst.is_file():
                        case["status"] = "roundtrip_failed"
                        continue
                    if sha256(src) != case["input_sha256"]:
                        raise RuntimeError("original fixture changed")
                    case["output_sha256"] = sha256(dst)
                    observed = inspect(r, dst)
                    case["fields"] = compare(e, observed)
                    if "bbox_mm" in observed:
                        case["max_bbox_error_mm"] = max(abs(a-b) for a, b in
                            zip(e["bbox_mm"], observed["bbox_mm"]))
                    case["status"] = "preserved" if all_preserved(case["fields"]) else "differences"
                except Exception as exc:
                    case.update(status="roundtrip_failed", error=str(exc))
    if git("rev-parse", "HEAD") != sha or git("status", "--porcelain", "--untracked-files=no"):
        report["source_changed"] = True
    (out / "report.json").write_text(json.dumps(report, ensure_ascii=False,
        indent=2, allow_nan=False) + "\n", encoding="utf-8")
    statuses = [c["status"] for c in report["cases"]]
    print(json.dumps({"source_sha": sha, "counts": {s: statuses.count(s)
        for s in sorted(set(statuses))}}, ensure_ascii=False))
    good = "reference_validated" if args.mode == "generate" else "preserved"
    return 0 if not report.get("source_changed") and all(s == good for s in statuses) else 1


if __name__ == "__main__":
    sys.exit(main())
