"""Independent OCCT reader/writer for the two analytic exchange fixtures.

Use a new output directory, not the input directory. With --nodes-export the
input is NODES output and measurement tolerances match the Rust fixture.
"""
from pathlib import Path
from math import pi, isclose
import argparse
import OCP
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepGProp import BRepGProp
from OCP.BRepBndLib import BRepBndLib
from OCP.Bnd import Bnd_Box
from OCP.GProp import GProp_GProps
from OCP.TopAbs import TopAbs_SOLID, TopAbs_FACE
from OCP.TopExp import TopExp_Explorer
from OCP.STEPControl import STEPControl_Reader, STEPControl_Writer, STEPControl_AsIs
from OCP.IFSelect import IFSelect_RetDone
from OCP.Interface import Interface_Static


def count(shape, kind):
    exp = TopExp_Explorer(shape, kind)
    n = 0
    while exp.More():
        n += 1
        exp.Next()
    return n


def read(path):
    reader = STEPControl_Reader()
    assert reader.ReadFile(str(path)) == IFSelect_RetDone, path
    assert reader.TransferRoots() > 0, path
    return reader.OneShape()


def check(shape, name, stage, nodes_export):
    assert BRepCheck_Analyzer(shape).IsValid(), (name, stage)
    closed = name == "hemisphere"
    solid_count = count(shape, TopAbs_SOLID)
    face_count = count(shape, TopAbs_FACE)
    assert solid_count == int(closed), (name, stage, solid_count)
    assert face_count >= (2 if closed else 1), (name, stage, face_count)
    a, v = GProp_GProps(), GProp_GProps()
    BRepGProp.SurfaceProperties_s(shape, a)
    BRepGProp.VolumeProperties_s(shape, v)
    bbox = Bnd_Box()
    BRepBndLib.AddOptimal_s(shape, bbox, False, False)
    limits = bbox.Get()
    expected = (-19, 1, 4, -7, 13, 10) if closed else (-8, 5, 2, -4, 9, 9)
    abs_tol = 0.02 if nodes_export else 1e-5
    rel_tol = 0.002 if nodes_export else 1e-8
    assert all(abs(x - y) <= abs_tol for x, y in zip(limits, expected)), (
        name, stage, limits
    )
    assert isclose(a.Mass(), 108 * pi if closed else 14 * pi, rel_tol=rel_tol)
    if closed:
        assert isclose(v.Mass(), 144 * pi, rel_tol=rel_tol)
        c = v.CentreOfMass()
        assert all(
            abs(x - y) <= abs_tol
            for x, y in zip((c.X(), c.Y(), c.Z()), (-13, 7, 6.25))
        )
    print(name, stage, "solid", solid_count, "faces", face_count,
          "area", a.Mass(), "volume", v.Mass() if closed else "N/A",
          "bbox", limits, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--nodes-export", action="store_true")
    args = parser.parse_args()
    assert args.source.resolve() != args.destination.resolve(), "Do not overwrite inputs"
    args.destination.mkdir(parents=True, exist_ok=True)
    print("OCP", OCP.__version__, flush=True)
    for name in ("hemisphere", "cylindrical_sheet"):
        shape = read(args.source / (name + ".step"))
        check(shape, name, "read", args.nodes_export)
        writer = STEPControl_Writer()
        assert Interface_Static.SetCVal_s("write.step.schema", "AP214IS")
        assert writer.Transfer(shape, STEPControl_AsIs) == IFSelect_RetDone
        out = args.destination / (name + ".step")
        assert writer.Write(str(out)) == IFSelect_RetDone
        check(read(out), name, "re-read", args.nodes_export)


if __name__ == "__main__":
    main()
