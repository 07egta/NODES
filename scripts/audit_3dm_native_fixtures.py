"""Round-trip committed Rhino/openNURBS files with an independent 8.17 reader."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOL = 1e-4  # absolute millimetres
FIXTURES = (
    ("opennurbs/v7_my_mesh.3dm", "2005fa39bbed5dace1dba3db5c494557289331c3", "mesh", 70, None, (9, 4, 1)),
    ("rhino/box_rhino8_a80.3dm", "bbfece021bfae7e7102eee1e711c519a62a601c0", "brep", 80, [0, 0, 0, 10, 20, 30], (6, 12, True)),
    ("rhino/control_rhino_box_a70.3dm", "06374ca3fca29835121c965a1ea59105879200f2", "brep", 70, [0, 0, 0, 10, 20, 30], (6, 12, True)),
    ("rhino/sheet_rhino8_a80.3dm", "00196bdbfe54aba51a35579af757a74c49586692", "brep", 80, [0, 0, 0, 20, 15, 0], (1, 4, False)),
)
UNITS = {"Millimeters": 1., "Centimeters": 10., "Meters": 1000., "Inches": 25.4,
         "Feet": 304.8, "Microns": .001, "Yards": 914.4}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def close(a, b):
    return len(a) == len(b) and all(
        math.isfinite(x) and math.isfinite(y) and abs(x-y) <= TOL
        for x, y in zip(a, b))


def xyz(p, factor):
    return [float(v)*factor for v in (p.X, p.Y, p.Z)]


def inspect(r, path):
    model = r.File3dm.Read(str(path))
    require(model is not None, "openNURBS rejected file")
    version = r.File3dm.ReadArchiveVersion(str(path))
    unit = next((u for u in UNITS if model.Settings.ModelUnitSystem ==
                 getattr(r.UnitSystem, u, None)), None)
    require(unit is not None, "unknown physical units")
    factor = UNITS[unit]
    objects = list(model.Objects)
    require(len(objects) == 1, "expected a single source/output object")
    obj = objects[0]
    g, a = obj.Geometry, obj.Attributes
    require(g.IsValid, "invalid geometry according to openNURBS")
    box = g.GetBoundingBox()
    bounds = xyz(box.Min, factor) + xyz(box.Max, factor)
    require(all(math.isfinite(x) for x in bounds), "nonfinite bounds")
    layer = model.Layers.FindIndex(a.LayerIndex) if a.LayerIndex >= 0 else None
    fields = {"name": a.Name or None, "object_color": list(a.ObjectColor),
              "color_source": str(a.ColorSource), "layer": layer.Name if layer else None,
              "layer_color": list(layer.Color) if layer else None,
              "material_source": str(a.MaterialSource),
              "material_index": a.MaterialIndex}
    result = {"archive": version, "unit": unit, "bbox_mm": bounds,
              "object_count": len(objects), "valid": True, "attributes": fields}
    if isinstance(g, r.Mesh):
        result["kind"] = "mesh"
        result["topology"] = [len(g.Vertices), g.Faces.TriangleCount, g.Faces.QuadCount]
        result["vertices_mm"] = sorted(xyz(g.Vertices[i], factor) for i in range(len(g.Vertices)))
        # Counts only: matching counts are NOT evidence of preservation of values.
        result["mesh_channels"] = {"normals": len(g.Normals), "colors": len(g.VertexColors),
                                   "texture_coordinates": len(g.TextureCoordinates)}
    elif isinstance(g, r.Brep):
        result["kind"] = "brep"
        result["topology"] = [len(g.Faces), len(g.Edges), bool(g.IsSolid)]
    else:
        result["kind"] = type(g).__name__
    return result


def classify(before, after):
    return {key: {"source": value, "output": after.get(key),
                  "status": ("not_exercised" if value is None or value == 0 else
                             "same_observation" if value == after.get(key) else
                             "changed_or_lost")}
            for key, value in before.items()}


def verify_source(source, kind, archive, bounds, topology):
    require(source["kind"] == kind and source["archive"] == archive,
            "unexpected source type/version")
    require(source["topology"] == list(topology), "unexpected source topology")
    if bounds is not None:
        require(close(source["bbox_mm"], bounds), "unexpected source physical bounds")


def verify_output(source, output):
    require(output["kind"] == source["kind"], "geometry type changed")
    require(output["archive"] == 70 and output["unit"] == "Millimeters",
            "output archive/unit contract changed")
    require(close(source["bbox_mm"], output["bbox_mm"]), "physical bounds changed")
    if source["kind"] == "brep":
        require(output["topology"] == source["topology"], "B-rep topology changed")
    else:
        n, triangles, quads = source["topology"]
        require(output["topology"] == [n, triangles+2*quads, 0],
                "unexpected triangulation")
        before, after = source["vertices_mm"], output["vertices_mm"]
        require(len(before) == len(after) and all(close(a, b) for a, b in zip(before, after)),
                "mesh vertex positions changed")


class SelfTests(unittest.TestCase):
    def test_bounds_reject_scale_and_nan(self):
        self.assertTrue(close([1., 2.], [1., 2.00001]))
        self.assertFalse(close([1., 2.], [25.4, 50.8]))
        self.assertFalse(close([1.], [math.nan]))

    def test_attribute_classification(self):
        result = classify({"name": "source", "normals": 9, "uv": 0},
                          {"name": None, "normals": 9, "uv": 0})
        self.assertEqual(result["name"]["status"], "changed_or_lost")
        self.assertEqual(result["normals"]["status"], "same_observation")
        self.assertEqual(result["uv"]["status"], "not_exercised")

    def test_quad_conversion_and_type(self):
        source = {"kind": "mesh", "archive": 70, "unit": "Millimeters",
                  "bbox_mm": [0, 0, 0, 1, 2, 3], "topology": [1, 4, 1],
                  "vertices_mm": [[1, 2, 3]]}
        output = dict(source, topology=[1, 6, 0])
        verify_output(source, output)
        with self.assertRaises(ValueError):
            verify_output(source, dict(output, kind="brep"))
        with self.assertRaises(ValueError):
            verify_output(source, dict(output, vertices_mm=[[1, 2, 4]]))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--sha")
    ap.add_argument("--probe", type=Path)
    ap.add_argument("--output", type=Path)
    args = ap.parse_args()
    if args.self_test:
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(SelfTests)
        return 0 if unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful() else 1
    if not all((args.sha, args.probe, args.output)):
        ap.error("--sha, --probe and --output required")
    import rhino3dm as r
    require(r.__version__ == "8.17.0", "wrong reference reader version")
    require(git("rev-parse", "HEAD") == args.sha, "wrong checkout")
    require(not git("status", "--porcelain", "--untracked-files=no"), "dirty tracked checkout")
    out = args.output.resolve()
    require(ROOT != out and ROOT not in out.parents, "output must be outside repository")
    out.mkdir(parents=True, exist_ok=False)
    report = {"checkout_sha": args.sha, "reader_version": r.__version__,
              "probe_sha256": digest(args.probe), "tolerance_mm": TOL,
              "scope": "geometry subset; not full fidelity certification", "cases": []}
    for name, blob, kind, archive, bounds, topology in FIXTURES:
        path = ROOT / "tests" / "fixtures" / name
        dest = out / path.name
        row = {"fixture": name, "expected_git_blob": blob}
        report["cases"].append(row)
        try:
            require(git("hash-object", str(path)) == blob, "fixture blob changed")
            row["input_sha256"] = digest(path)
            row["source"] = inspect(r, path)
            verify_source(row["source"], kind, archive, bounds, topology)
            proc = subprocess.run([str(args.probe.resolve()), kind, str(path), str(dest)],
                                  capture_output=True, text=True, timeout=60, errors="replace")
            row["nodes"] = {"returncode": proc.returncode,
                            "stdout": proc.stdout, "stderr": proc.stderr}
            require(proc.returncode == 0, "NODES probe failed")
            row["output_sha256"] = digest(dest)
            row["output"] = inspect(r, dest)
            row["attribute_observations"] = classify(row["source"]["attributes"],
                                                     row["output"]["attributes"])
            if kind == "mesh":
                row["mesh_channel_counts"] = classify(row["source"]["mesh_channels"],
                                                       row["output"]["mesh_channels"])
                row["representation_change"] = "quad base converted to two triangles"
            else:
                row["representation_change"] = "planar topology reconstructed; carrier and identity not certified"
            verify_output(row["source"], row["output"])
            row["geometry_subset_pass"] = True
        except Exception as exc:
            row["geometry_subset_pass"] = False
            row["error"] = str(exc)
        finally:
            (out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False,
                                                       allow_nan=False), encoding="utf-8")
    return 0 if all(c["geometry_subset_pass"] for c in report["cases"]) else 1


if __name__ == "__main__":
    raise SystemExit(main())
