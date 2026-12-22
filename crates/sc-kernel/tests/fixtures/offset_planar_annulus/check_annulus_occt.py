"""Independent exact geometry check of the actual NODES quarter-annulus STEP."""
from math import cos, pi, sin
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


def map_shapes(shape, kind):
    entries = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, kind, entries)
    return entries


path = Path(sys.argv[1])
reader = STEPControl_Reader()
assert reader.ReadFile(str(path)) == IFSelect_RetDone
assert reader.NbRootsForTransfer() > 0 and reader.TransferRoots() > 0, "no mapped CAD product"
shape = reader.OneShape()
counts = tuple(map_shapes(shape, kind).Extent() for kind in
               (TopAbs_SHELL, TopAbs_FACE, TopAbs_WIRE, TopAbs_EDGE, TopAbs_SOLID))
assert counts == (1, 1, 1, 4, 0), counts
assert not BRep_Tool.IsClosed_s(map_shapes(shape, TopAbs_SHELL).FindKey(1))
assert BRepCheck_Analyzer(shape).IsValid()
face = TopoDS.Face_s(map_shapes(shape, TopAbs_FACE).FindKey(1))
props = GProp_GProps()
BRepGProp.SurfaceProperties_s(face, props, 1e-12, False)
area = props.Mass()
assert abs(area - 11 * pi) < 1e-5, area
dots = []
distances = []
for r, angle, inside in ((10.2, 0.2, True), (11, pi/4, True), (11.8, 1.3, True),
                         (9.8, pi/4, False), (12.2, pi/4, False), (11, -0.1, False)):
    p = gp_Pnt(r*cos(angle), r*sin(angle), 3.)
    vertex = BRepBuilderAPI_MakeVertex(p).Vertex()
    nearest = BRepExtrema_DistShapeShape(vertex, face)
    assert nearest.IsDone() and nearest.NbSolution() > 0
    if not inside:
        assert nearest.Value() > 0.19, (r, angle, nearest.Value())
        continue
    assert nearest.Value() < 1e-5, (r, angle, nearest.Value())
    distances.append(nearest.Value())
    supports = [i for i in range(1, nearest.NbSolution()+1)
                if nearest.SupportTypeShape2(i) == BRepExtrema_IsInFace]
    assert supports, (r, angle)
    u, v = nearest.ParOnFaceS2(supports[0])
    loc, du, dv = gp_Pnt(), gp_Vec(), gp_Vec()
    BRepAdaptor_Surface(face).D1(u, v, loc, du, dv)
    normal = du.Crossed(dv).Normalized()
    if face.Orientation() == TopAbs_REVERSED:
        normal.Reverse()
    assert normal.Z() > 1 - 1e-6, (r, angle, normal.Z())
    dots.append(normal.Z())
print(f"OCP {OCP.__version__}: open quarter annulus PASS counts={counts}, area={area:.10f}mm², "
      f"max_inside_distance={max(distances):.3g}mm, min_upward_dot={min(dots):.10f}")
