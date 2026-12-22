"""Independent exact analytic and topology checks on real NODES STEP writer output."""
import math
from pathlib import Path
import sys

import OCP
from OCP.BRep import BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Surface
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeVertex
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepExtrema import BRepExtrema_DistShapeShape, BRepExtrema_IsInFace
from OCP.BRepGProp import BRepGProp
from OCP.GProp import GProp_GProps
from OCP.gp import gp_Pnt, gp_Vec
from OCP.IFSelect import IFSelect_RetDone
from OCP.STEPControl import STEPControl_Reader
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED, TopAbs_SHELL, TopAbs_SOLID, TopAbs_WIRE
from OCP.TopExp import TopExp
from OCP.TopTools import TopTools_IndexedMapOfShape
from OCP.TopoDS import TopoDS


def analytic_point(z, phase, tilted):
    x = 5 * math.cos(phase) - z * math.sin(phase)
    y = 5 * math.sin(phase) + z * math.cos(phase)
    if tilted:
        return (0.6 * x + 0.8 * z + 17, y - 11, -0.8 * x + 0.6 * z + 13)
    return x, y, z


def outward(z, phase, tilted):
    x, y, _ = analytic_point(z, phase, False)
    if tilted:
        return gp_Vec(0.6 * x - 0.8 * z, y, -0.8 * x - 0.6 * z)
    return gp_Vec(x, y, -z)


def mapped(shape, kind):
    entries = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, kind, entries)
    return entries


def check(path):
    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone:
        raise AssertionError("reader refused STEP file")
    if reader.NbRootsForTransfer() < 1 or reader.TransferRoots() < 1:
        raise AssertionError("reader found no transferable root")
    shape = reader.OneShape()
    counts = tuple(mapped(shape, kind).Extent() for kind in
                   (TopAbs_SHELL, TopAbs_FACE, TopAbs_WIRE, TopAbs_EDGE, TopAbs_SOLID))
    assert counts == (1, 1, 1, 4, 0), ("shell/face/wire/edge/solid", counts)
    assert not BRep_Tool.IsClosed_s(mapped(shape, TopAbs_SHELL).FindKey(1)), "sheet must remain open"
    assert BRepCheck_Analyzer(shape).IsValid(), "invalid open B-rep"
    face = TopoDS.Face_s(mapped(shape, TopAbs_FACE).FindKey(1))
    gprop = GProp_GProps()
    estimate = BRepGProp.SurfaceProperties_s(face, gprop, 1e-12, False)
    primitive = lambda z: 0.5*z*math.sqrt(25+2*z*z) + 25/(2*math.sqrt(2))*math.asinh(math.sqrt(2)*z/5)
    target = (primitive(12) - primitive(10)) * math.pi/2
    area = gprop.Mass()
    assert abs(area-target) < 1e-5, (area, target, estimate)
    tilted = path.name.startswith("tilted")
    sense = -1 if path.name.startswith("inward") else 1
    exterior = []
    interior = []
    directed = []
    for z, phase, inside in ((10.25, 0.3, True), (11, math.pi/4, True), (11.75, 1.2, True),
                             (11, -0.1, False), (11, math.pi/2+0.1, False)):
        point = analytic_point(z, phase, tilted)
        vertex = BRepBuilderAPI_MakeVertex(gp_Pnt(*point)).Vertex()
        extrema = BRepExtrema_DistShapeShape(vertex, face)
        assert extrema.IsDone() and extrema.NbSolution() > 0
        distance = extrema.Value()
        if not inside:
            assert distance > 0.5, (z, phase, distance)
            exterior.append(distance)
            continue
        assert distance < 1e-5, (z, phase, distance)
        interior.append(distance)
        matches = [k for k in range(1, extrema.NbSolution()+1)
                   if extrema.SupportTypeShape2(k) == BRepExtrema_IsInFace]
        assert matches, ("expected an interior UV solution", z, phase)
        u, v = extrema.ParOnFaceS2(matches[0])
        location, du, dv = gp_Pnt(), gp_Vec(), gp_Vec()
        BRepAdaptor_Surface(face).D1(u, v, location, du, dv)
        normal = du.Crossed(dv)
        if face.Orientation() == TopAbs_REVERSED:
            normal.Reverse()
        dot = normal.Normalized().Dot(outward(z, phase, tilted).Normalized())
        assert sense * dot > 1 - 1e-6, (z, phase, dot, sense)
        directed.append(dot)
    print(f"{path.name}: PASS counts={counts}, area={area:.10f} mm^2, area_error={abs(area-target):.3g}, "
          f"max_inside={max(interior):.3g}mm, min_outside={min(exterior):.6g}mm, raw_outward_dots={directed!r}")


if __name__ == "__main__":
    print("OCP", OCP.__version__)
    root = Path(sys.argv[1])
    failures = []
    for name in ("canonical-native.step", "tilted-native.step", "inward-native.step"):
        try:
            check(root / name)
        except Exception as exc:
            failures.append(name)
            print(f"{name}: FAIL: {exc!s}")
    if failures:
        raise SystemExit("Failed: " + ", ".join(failures))
